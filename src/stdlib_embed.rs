//! Embedded pure-Python standard library.
//!
//! `build.rs` packs `hydro/stdlib/py` into the executable (zstd-compressed).
//! A released `tea` has no Hydro checkout next to it, yet Hydro resolves
//! `import getpass`, `subprocess`, `urllib.*`, `email.*` and friends from that
//! tree. On first use the bundle is unpacked into
//! `$XDG_CACHE_HOME/tea/stdlib/<hash>/py` and `HYDRO_STDLIB_DIR` points the
//! frontend at it. The unpacked tree is verified by a marker file and published
//! with an atomic rename, so concurrent `tea` processes cannot see a partial
//! tree. An explicit `HYDRO_STDLIB_DIR` always wins.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::raw::{c_char, c_uint, c_void};
use std::path::{Path, PathBuf};

#[link(name = "zstd")]
extern "C" {
    fn ZSTD_decompress(
        destination: *mut c_void,
        destination_capacity: usize,
        source: *const c_void,
        compressed_size: usize,
    ) -> usize;
    fn ZSTD_isError(code: usize) -> c_uint;
    fn ZSTD_getErrorName(code: usize) -> *const c_char;
}

/// Marker written last inside an unpacked tree.
const COMPLETE_MARKER: &str = ".tea-complete";

#[cfg(tea_embedded_stdlib)]
fn embedded() -> Option<(&'static [u8], &'static str, usize)> {
    Some((
        include_bytes!(concat!(env!("OUT_DIR"), "/hydro_stdlib.bin.zst")),
        env!("TEA_EMBEDDED_STDLIB_HASH"),
        env!("TEA_EMBEDDED_STDLIB_SIZE")
            .parse()
            .expect("TEA_EMBEDDED_STDLIB_SIZE is a byte count"),
    ))
}

#[cfg(not(tea_embedded_stdlib))]
fn embedded() -> Option<(&'static [u8], &'static str, usize)> {
    None
}

/// Points `HYDRO_STDLIB_DIR` at the embedded standard library when the user has
/// not chosen a directory. Failures are ignored: Hydro then falls back to its
/// own search (a checkout or a tree shipped next to the executable).
pub(crate) fn install() {
    if env::var_os("HYDRO_STDLIB_DIR").is_some_and(|value| !value.is_empty()) {
        return;
    }
    let Some((compressed, hash, size)) = embedded() else {
        return;
    };
    if let Ok(directory) = unpack(compressed, hash, size, &cache_root()) {
        env::set_var("HYDRO_STDLIB_DIR", directory);
    }
}

/// `$XDG_CACHE_HOME/tea/stdlib`, falling back to `~/.cache/tea/stdlib`.
fn cache_root() -> PathBuf {
    let xdg = env::var_os("XDG_CACHE_HOME").filter(|value| !value.is_empty());
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    cache_root_from(xdg.as_deref(), home.as_deref(), env::temp_dir())
}

fn cache_root_from(xdg: Option<&OsStr>, home: Option<&Path>, fallback: PathBuf) -> PathBuf {
    let base = match xdg {
        Some(value) if Path::new(value).is_absolute() => PathBuf::from(value),
        _ => match home {
            Some(home) => home.join(".cache"),
            None => fallback,
        },
    };
    base.join("tea").join("stdlib")
}

/// Unpacks the bundle into `<root>/<hash>/py` and returns that directory.
fn unpack(compressed: &[u8], hash: &str, size: usize, root: &Path) -> io::Result<PathBuf> {
    let final_dir = root.join(hash);
    let tree = final_dir.join("py");
    if final_dir.join(COMPLETE_MARKER).is_file() && tree.is_dir() {
        return Ok(tree);
    }
    fs::create_dir_all(root)?;
    let temporary = root.join(format!("{hash}.tmp.{}", std::process::id()));
    let _ = fs::remove_dir_all(&temporary);
    let result = write_tree(compressed, size, &temporary);
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&temporary);
        return Err(error);
    }
    match fs::rename(&temporary, &final_dir) {
        Ok(()) => Ok(tree),
        Err(_) => {
            // Another process published the same tree first.
            let _ = fs::remove_dir_all(&temporary);
            if final_dir.join(COMPLETE_MARKER).is_file() && tree.is_dir() {
                Ok(tree)
            } else {
                Err(io::Error::other(
                    "cannot publish the unpacked standard library",
                ))
            }
        }
    }
}

fn write_tree(compressed: &[u8], size: usize, destination: &Path) -> io::Result<()> {
    let mut bundle = vec![0u8; size];
    // SAFETY: both buffers are valid for the lengths passed.
    let written = unsafe {
        ZSTD_decompress(
            bundle.as_mut_ptr().cast(),
            bundle.len(),
            compressed.as_ptr().cast(),
            compressed.len(),
        )
    };
    // SAFETY: `ZSTD_isError` only inspects the integer.
    if unsafe { ZSTD_isError(written) } != 0 {
        // SAFETY: zstd returns a static NUL-terminated name.
        let name = unsafe { std::ffi::CStr::from_ptr(ZSTD_getErrorName(written)) };
        return Err(io::Error::other(format!(
            "cannot decompress the standard library bundle: {}",
            name.to_string_lossy()
        )));
    }
    if written != size {
        return Err(io::Error::other(
            "standard library bundle has the wrong size",
        ));
    }
    let py = destination.join("py");
    fs::create_dir_all(&py)?;
    let mut offset = 0usize;
    while offset < bundle.len() {
        let path_len = read_u32(&bundle, &mut offset)? as usize;
        let relative = take(&bundle, &mut offset, path_len)?;
        let relative = std::str::from_utf8(relative)
            .map_err(|_| io::Error::other("bundle path is not UTF-8"))?;
        let data_len = read_u64(&bundle, &mut offset)? as usize;
        let data = take(&bundle, &mut offset, data_len)?;
        if relative
            .split('/')
            .any(|part| part.is_empty() || part == "..")
        {
            return Err(io::Error::other("bundle path escapes the tree"));
        }
        let target = py.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, data)?;
    }
    fs::write(destination.join(COMPLETE_MARKER), b"ok\n")
}

fn take<'a>(bundle: &'a [u8], offset: &mut usize, length: usize) -> io::Result<&'a [u8]> {
    let end = offset
        .checked_add(length)
        .filter(|end| *end <= bundle.len())
        .ok_or_else(|| io::Error::other("truncated standard library bundle"))?;
    let slice = &bundle[*offset..end];
    *offset = end;
    Ok(slice)
}

fn read_u32(bundle: &[u8], offset: &mut usize) -> io::Result<u32> {
    let bytes = take(bundle, offset, 4)?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

fn read_u64(bundle: &[u8], offset: &mut usize) -> io::Result<u64> {
    let bytes = take(bundle, offset, 8)?;
    Ok(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_root_prefers_an_absolute_xdg_directory() {
        let root = cache_root_from(
            Some(OsStr::new("/xdg")),
            Some(Path::new("/home/u")),
            PathBuf::from("/tmp"),
        );
        assert_eq!(root, PathBuf::from("/xdg/tea/stdlib"));
        let relative = cache_root_from(
            Some(OsStr::new("rel")),
            Some(Path::new("/home/u")),
            PathBuf::from("/tmp"),
        );
        assert_eq!(relative, PathBuf::from("/home/u/.cache/tea/stdlib"));
    }

    #[test]
    fn truncated_bundles_are_rejected() {
        let mut offset = 0;
        assert!(read_u32(&[1, 2], &mut offset).is_err());
    }
}
