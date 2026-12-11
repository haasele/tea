//! Build script for the `tea` CLI.
//!
//! `tea run` loads CPython stable-ABI (abi3) extension modules with `dlopen`.
//! Such a module resolves the CPython C API against the symbols of the
//! process that loaded it, so the `tea` executable has to export its own
//! (dynamically linked) definitions: `--export-dynamic` adds them to the
//! dynamic symbol table. No `libpython` is linked; the extension only uses the
//! limited API that the host interpreter provides.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
    }
}
