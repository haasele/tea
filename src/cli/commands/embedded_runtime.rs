//! Embedded Hydro runtime static library.
//!
//! `build.rs` compiles `libhydro_runtime.a` and embeds a zstd-compressed copy
//! in the `tea` binary. An AOT build extracts that archive into the per-user
//! cache and links against the extracted file, so no separate static library
//! has to be installed next to the executable.
//!
//! `TEA_SKIP_EMBED=1` builds without the archive; the extraction helpers are
//! still compiled so `doctor` can report the state and the tests can exercise
//! the cache logic with a fake archive.
//!
//! Decompression uses the system `libzstd` that the Hydro runtime already
//! links (its `_zstd` module has the same dependency). The `zstd` crate is a
//! build dependency only: adding it as a runtime dependency would make its
//! bundled static library shadow the system one and hide the `ZDICT_*`
//! symbols Hydro needs.

use std::env;
use std::ffi::{CStr, OsStr};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::raw::{c_char, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const RUNTIME_LIB_NAME: &str = "libhydro_runtime.a";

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

/// Offset basis of FNV-1a; matches the hash emitted by `build.rs`.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// Prime of FNV-1a.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The runtime library compiled into this binary.
pub(crate) struct EmbeddedRuntime {
    /// zstd-compressed `libhydro_runtime.a`.
    pub(crate) compressed: &'static [u8],
    /// Hex FNV-1a of the uncompressed archive.
    pub(crate) hash: &'static str,
    /// Uncompressed archive size in bytes.
    pub(crate) size: u64,
}

#[cfg(tea_embedded_runtime)]
pub(crate) fn embedded() -> Option<EmbeddedRuntime> {
    Some(EmbeddedRuntime {
        compressed: include_bytes!(concat!(env!("OUT_DIR"), "/hydro_runtime.a.zst")),
        hash: env!("TEA_EMBEDDED_RUNTIME_HASH"),
        size: env!("TEA_EMBEDDED_RUNTIME_SIZE")
            .parse()
            .expect("TEA_EMBEDDED_RUNTIME_SIZE is a byte count"),
    })
}

#[cfg(not(tea_embedded_runtime))]
pub(crate) fn embedded() -> Option<EmbeddedRuntime> {
    None
}

/// Cache path for the archive with `hash`.
pub(crate) fn cache_path(hash: &str) -> PathBuf {
    cache_root().join(hash).join(RUNTIME_LIB_NAME)
}

/// Extracts the embedded archive into the cache, reusing a verified copy.
pub(crate) fn extract() -> Result<PathBuf, String> {
    let Some(runtime) = embedded() else {
        return Err(String::from(
            "this build has no embedded runtime (TEA_SKIP_EMBED)",
        ));
    };
    extract_into(
        runtime.compressed,
        runtime.hash,
        runtime.size,
        &cache_root(),
    )
    .map_err(|error| error.to_string())
}

/// `$XDG_CACHE_HOME/tea/runtime`, falling back to `~/.cache/tea/runtime`.
fn cache_root() -> PathBuf {
    let xdg = env::var_os("XDG_CACHE_HOME").filter(|value| !value.is_empty());
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    cache_root_from(xdg.as_deref(), home.as_deref(), env::temp_dir())
}

fn cache_root_from(xdg: Option<&OsStr>, home: Option<&Path>, fallback: PathBuf) -> PathBuf {
    // The XDG base directory spec says a relative XDG_CACHE_HOME is invalid.
    let base = match xdg {
        Some(value) if Path::new(value).is_absolute() => PathBuf::from(value),
        _ => match home {
            Some(home) => home.join(".cache"),
            None => fallback,
        },
    };
    base.join("tea").join("runtime")
}

/// Decompresses `compressed` into `<root>/<hash>/libhydro_runtime.a`.
///
/// A verified existing copy is reused. New copies are written to a unique
/// temporary file in the same directory, verified, and renamed into place, so
/// concurrent `tea` processes can race safely: every published file is
/// complete and has the expected hash.
fn extract_into(compressed: &[u8], hash: &str, size: u64, root: &Path) -> io::Result<PathBuf> {
    let directory = root.join(hash);
    fs::create_dir_all(&directory).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "cannot create the runtime cache directory '{}': {error}",
                directory.display()
            ),
        )
    })?;

    let target = directory.join(RUNTIME_LIB_NAME);
    if verified(&target, hash, size) {
        return Ok(target);
    }

    let (temporary, mut file) = create_temporary(&directory)?;
    let decompressed = write_archive(compressed, &mut file, size);
    drop(file);
    if let Err(error) = decompressed {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if !verified(&temporary, hash, size) {
        let _ = fs::remove_file(&temporary);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the decompressed runtime library does not match the embedded hash",
        ));
    }

    match fs::rename(&temporary, &target) {
        Ok(()) => Ok(target),
        Err(error) => {
            // Another process may have published a verified copy between the
            // check above and our rename (or the platform refuses to replace
            // an existing file).
            let published = verified(&target, hash, size);
            let _ = fs::remove_file(&temporary);
            if published {
                Ok(target)
            } else {
                Err(io::Error::new(
                    error.kind(),
                    format!(
                        "cannot publish the runtime cache file '{}': {error}",
                        target.display()
                    ),
                ))
            }
        }
    }
}

/// Decodes the archive into the already-created temporary file.
fn write_archive(compressed: &[u8], file: &mut File, expected_size: u64) -> io::Result<()> {
    let bytes = decompress(compressed, expected_size)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}

/// One-shot zstd decompression into a buffer of exactly `size` bytes.
fn decompress(compressed: &[u8], size: u64) -> io::Result<Vec<u8>> {
    let capacity = usize::try_from(size).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the embedded runtime library is too large: {size} bytes"),
        )
    })?;
    let mut output = vec![0u8; capacity];
    // SAFETY: both buffers are valid for the lengths passed; `output` is
    // writable for `capacity` bytes and `compressed` is read-only.
    let decoded = unsafe {
        ZSTD_decompress(
            output.as_mut_ptr().cast(),
            capacity,
            compressed.as_ptr().cast(),
            compressed.len(),
        )
    };
    // SAFETY: `ZSTD_isError` only inspects the returned code.
    if unsafe { ZSTD_isError(decoded) } != 0 {
        // SAFETY: libzstd returns a static NUL-terminated error name.
        let message = unsafe { CStr::from_ptr(ZSTD_getErrorName(decoded)) };
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("libzstd: {}", message.to_string_lossy()),
        ));
    }
    if decoded != capacity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the embedded runtime library has {decoded} bytes, expected {capacity}"),
        ));
    }
    Ok(output)
}

fn create_temporary(directory: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    for _ in 0..32 {
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(
            "{RUNTIME_LIB_NAME}.{}.{serial}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "cannot create a temporary runtime cache file in '{}'",
            directory.display()
        ),
    ))
}

/// Whether `path` exists with exactly `size` bytes and hash `hash`.
fn verified(path: &Path, hash: &str, size: u64) -> bool {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == size => {}
        _ => return false,
    }
    hash_file(path).is_ok_and(|actual| actual == hash)
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = FNV_OFFSET_BASIS;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash = fnv1a_update(hash, &buffer[..read]);
    }
    Ok(format!("{hash:016x}"))
}

fn fnv1a_update(hash: u64, bytes: &[u8]) -> u64 {
    let mut hash = hash;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
fn fnv1a(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a_update(FNV_OFFSET_BASIS, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    /// Isolated cache root, removed on drop.
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "tea-embedded-test-{}-{name}-{unique}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("failed to create test cache root");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// `fake_archive()` compressed with `zstd -19`. Keeping the frame as a
    /// fixture avoids adding a compressor (and its libzstd symbols) to the
    /// test binary.
    const FAKE_ARCHIVE_ZSTD: &[u8] = &[
        0x28, 0xb5, 0x2f, 0xfd, 0x64, 0xc0, 0x07, 0x65, 0x01, 0x00, 0x34, 0x02, 0x21, 0x3c, 0x61,
        0x72, 0x63, 0x68, 0x3e, 0x0a, 0x66, 0x61, 0x6b, 0x65, 0x20, 0x68, 0x79, 0x64, 0x72, 0x6f,
        0x20, 0x72, 0x75, 0x6e, 0x74, 0x69, 0x6d, 0x65, 0x20, 0x61, 0x72, 0x63, 0x68, 0x69, 0x76,
        0x65, 0x0a, 0x01, 0x00, 0xd3, 0x84, 0xf1, 0xd5, 0x13, 0xe5, 0x5a, 0xfa, 0x04,
    ];

    fn fake_archive() -> Vec<u8> {
        b"!<arch>\nfake hydro runtime archive\n".repeat(64)
    }

    #[test]
    fn decompresses_the_zstd_fixture() {
        let data = fake_archive();
        assert_eq!(
            decompress(FAKE_ARCHIVE_ZSTD, data.len() as u64).expect("decompression failed"),
            data
        );
    }

    #[test]
    fn rejects_a_corrupt_zstd_frame() {
        let error = decompress(b"not zstd", 1024).expect_err("garbage must be rejected");
        assert!(error.to_string().contains("libzstd"), "{error}");
    }

    #[test]
    fn extracts_the_archive_into_the_cache() {
        let root = TempDir::new("extract");
        let data = fake_archive();
        let hash = fnv1a(&data);

        let path = extract_into(FAKE_ARCHIVE_ZSTD, &hash, data.len() as u64, root.path())
            .expect("extraction failed");

        assert_eq!(path, root.path().join(&hash).join(RUNTIME_LIB_NAME));
        assert_eq!(fs::read(&path).expect("extracted file"), data);
    }

    #[test]
    fn reuses_a_verified_copy() {
        let root = TempDir::new("reuse");
        let data = fake_archive();
        let hash = fnv1a(&data);
        let first = extract_into(FAKE_ARCHIVE_ZSTD, &hash, data.len() as u64, root.path())
            .expect("first extraction failed");

        // A corrupted "embedded" payload must not be decoded again: the cache
        // hit is already verified.
        let second = extract_into(b"not zstd", &hash, data.len() as u64, root.path())
            .expect("cached extraction must not decode again");

        assert_eq!(first, second);
        assert_eq!(fs::read(&second).expect("cached file"), data);
    }

    #[test]
    fn replaces_a_corrupt_cache_file() {
        let root = TempDir::new("repair");
        let data = fake_archive();
        let hash = fnv1a(&data);
        let directory = root.path().join(&hash);
        fs::create_dir_all(&directory).expect("cache directory");
        fs::write(directory.join(RUNTIME_LIB_NAME), b"truncated").expect("corrupt cache file");

        let path = extract_into(FAKE_ARCHIVE_ZSTD, &hash, data.len() as u64, root.path())
            .expect("extraction failed");

        assert_eq!(fs::read(&path).expect("repaired file"), data);
    }

    #[test]
    fn rejects_a_short_archive() {
        let root = TempDir::new("short");
        let data = fake_archive();
        let hash = fnv1a(&data);

        let error = extract_into(FAKE_ARCHIVE_ZSTD, &hash, data.len() as u64 + 1, root.path())
            .expect_err("a size mismatch must be rejected");

        assert!(error.to_string().contains("expected"), "{error}");
        assert!(
            !root.path().join(&hash).join(RUNTIME_LIB_NAME).exists(),
            "a rejected archive must not be published"
        );
    }

    #[test]
    fn concurrent_extractions_agree() {
        let root = Arc::new(TempDir::new("concurrent"));
        let data = Arc::new(fake_archive());
        let hash = Arc::new(fnv1a(&data));

        let mut workers = Vec::new();
        for _ in 0..8 {
            let root = Arc::clone(&root);
            let data = Arc::clone(&data);
            let hash = Arc::clone(&hash);
            workers.push(std::thread::spawn(move || {
                extract_into(
                    FAKE_ARCHIVE_ZSTD,
                    hash.as_str(),
                    data.len() as u64,
                    root.path(),
                )
                .expect("concurrent extraction failed")
            }));
        }
        for worker in workers {
            let path = worker.join().expect("worker panicked");
            assert_eq!(fs::read(&path).expect("extracted file"), *data);
        }
    }

    #[test]
    fn cache_root_prefers_an_absolute_xdg_cache_home() {
        let xdg = Path::new("/tmp/xdg-cache");
        assert_eq!(
            cache_root_from(
                Some(xdg.as_os_str()),
                Some(Path::new("/home/user")),
                PathBuf::from("/fallback")
            ),
            PathBuf::from("/tmp/xdg-cache/tea/runtime")
        );
    }

    #[test]
    fn cache_root_falls_back_to_home_then_temp() {
        assert_eq!(
            cache_root_from(
                None,
                Some(Path::new("/home/user")),
                PathBuf::from("/fallback")
            ),
            PathBuf::from("/home/user/.cache/tea/runtime")
        );
        assert_eq!(
            cache_root_from(
                Some(OsStr::new("relative-cache")),
                Some(Path::new("/home/user")),
                PathBuf::from("/fallback")
            ),
            PathBuf::from("/home/user/.cache/tea/runtime")
        );
        assert_eq!(
            cache_root_from(None, None, PathBuf::from("/fallback")),
            PathBuf::from("/fallback/tea/runtime")
        );
    }
}
