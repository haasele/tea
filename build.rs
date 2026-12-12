//! Build script for the `tea` CLI.
//!
//! `tea run` loads CPython stable-ABI (abi3) extension modules with `dlopen`.
//! Such a module resolves the CPython C API against the symbols of the
//! process that loaded it, so the `tea` executable has to export its own
//! (dynamically linked) definitions: `--export-dynamic` adds them to the
//! dynamic symbol table. No `libpython` is linked; the extension only uses the
//! limited API that the host interpreter provides.
//!
//! The same script builds the Hydro runtime static library and embeds a
//! zstd-compressed copy into the `tea` binary, so `tea build` works without a
//! `libhydro_runtime.a` shipped next to the executable. The nested build uses
//! its own target directory under `OUT_DIR` and is skipped entirely with
//! `TEA_SKIP_EMBED=1` or replaced by `TEA_RUNTIME_LIB_PREBUILT=<path>`.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Compression level for the embedded archive. Level 10 keeps the build fast
/// while shrinking the ~140 MB release archive to roughly 40 MB.
const COMPRESSION_LEVEL: i32 = 10;

/// Name of the compressed archive inside `OUT_DIR`.
const EMBEDDED_ARCHIVE: &str = "hydro_runtime.a.zst";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(tea_embedded_runtime)");
    // Environment escapes must re-run the script in both directions.
    println!("cargo:rerun-if-env-changed=TEA_SKIP_EMBED");
    println!("cargo:rerun-if-env-changed=TEA_RUNTIME_LIB_PREBUILT");
    println!("cargo:rerun-if-env-changed=TEA_RELEASE_VERSION");
    println!("cargo:rerun-if-env-changed=TARGET");

    // The full target triple is only available to build scripts; the JIT
    // startup banner and `tea doctor` report it.
    let target = std::env::var("TARGET").unwrap_or_else(|_| {
        format!(
            "{}-{}",
            std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default(),
            std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default()
        )
    });
    println!("cargo:rustc-env=TEA_TARGET={target}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
    }

    if skip_embed() {
        return;
    }

    println!("cargo:rerun-if-changed=../hydro/crates");
    println!("cargo:rerun-if-changed=../hydro/Cargo.toml");
    println!("cargo:rerun-if-changed=../hydro/Cargo.lock");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let archive = match env::var_os("TEA_RUNTIME_LIB_PREBUILT").filter(|value| !value.is_empty()) {
        Some(value) => {
            let path = PathBuf::from(value);
            println!("cargo:rerun-if-changed={}", path.display());
            if !path.is_file() {
                panic!(
                    "TEA_RUNTIME_LIB_PREBUILT='{}' does not name a file",
                    path.display()
                );
            }
            path
        }
        None => build_runtime_archive(&out_dir),
    };

    let bytes = fs::read(&archive).unwrap_or_else(|error| {
        panic!(
            "cannot read the Hydro runtime archive '{}': {error}",
            archive.display()
        )
    });
    let compressed = zstd::stream::encode_all(bytes.as_slice(), COMPRESSION_LEVEL)
        .unwrap_or_else(|error| panic!("cannot compress the Hydro runtime archive: {error}"));
    let destination = out_dir.join(EMBEDDED_ARCHIVE);
    fs::write(&destination, &compressed).unwrap_or_else(|error| {
        panic!(
            "cannot write the embedded Hydro runtime archive '{}': {error}",
            destination.display()
        )
    });

    println!("cargo:rustc-cfg=tea_embedded_runtime");
    println!(
        "cargo:rustc-env=TEA_EMBEDDED_RUNTIME_HASH={:016x}",
        fnv1a(&bytes)
    );
    println!("cargo:rustc-env=TEA_EMBEDDED_RUNTIME_SIZE={}", bytes.len());
}

/// `TEA_SKIP_EMBED=1` builds `tea` without an embedded runtime.
fn skip_embed() -> bool {
    env::var_os("TEA_SKIP_EMBED").is_some_and(|value| !value.is_empty() && value != "0")
}

/// Builds `libhydro_runtime.a` in the release profile as a nested cargo
/// invocation and returns the archive path.
///
/// The nested build gets its own target directory, so it never touches the
/// checkout's `target/`. `MAKEFLAGS`/`CARGO_MAKEFLAGS` carry the outer
/// jobserver descriptors and are removed: a nested cargo that inherited them
/// would wait for tokens the build script never hands out.
fn build_runtime_archive(out_dir: &Path) -> PathBuf {
    let cargo = env::var_os("CARGO").expect("cargo sets CARGO for build scripts");
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let manifest = manifest_dir.join("../hydro/Cargo.toml");
    let target_dir = out_dir.join("hydro-runtime-target");
    let started = std::time::Instant::now();

    eprintln!("tea-build: building the Hydro runtime staticlib (release profile)");

    let mut command = Command::new(&cargo);
    command
        .arg("build")
        .arg("--release")
        .arg("-p")
        .arg("hydro-runtime")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(&target_dir)
        // Never rewrite the sibling checkout's lockfile.
        .arg("--locked");
    command.env_remove("CARGO_ENCODED_RUSTFLAGS");
    command.env_remove("MAKEFLAGS");
    command.env_remove("CARGO_MAKEFLAGS");
    if let Some(jobs) = env::var_os("CARGO_BUILD_JOBS").filter(|value| !value.is_empty()) {
        command.env("CARGO_BUILD_JOBS", jobs);
    }

    let output = command.output().unwrap_or_else(|error| {
        panic!(
            "cannot run the nested Hydro runtime build with '{}': {error}",
            Path::new(&cargo).display()
        )
    });
    if !output.status.success() {
        let _ = io::stdout().write_all(&output.stdout);
        let _ = io::stderr().write_all(&output.stderr);
        panic!(
            "the nested Hydro runtime build failed ({}); run \
             `cargo build --release -p hydro-runtime --manifest-path {}` to see the \
             full diagnostics, or set TEA_RUNTIME_LIB_PREBUILT=<path>",
            output.status,
            manifest.display()
        );
    }

    let archive = target_dir.join("release").join("libhydro_runtime.a");
    if !archive.is_file() {
        panic!(
            "the nested Hydro runtime build did not produce '{}'",
            archive.display()
        );
    }
    eprintln!(
        "tea-build: Hydro runtime staticlib ready in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    archive
}

/// FNV-1a over the archive bytes; used as the content hash for the extraction
/// cache. The value only has to identify this archive, not resist attackers.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
