//! `tea doctor`: report the toolchain and environment the CLI will use.
//!
//! The report answers the two questions that decide whether `infuse`/`build`
//! work: is a C compiler available, and can the runtime staticlib be found.

use std::env;
use std::ffi::OsString;
use std::process::{Command, ExitCode};

use super::build::{embedded_runtime_active, runtime_lib_status};
use super::embedded_runtime;
use crate::cli::args::{apply_verbosity, Verbosity};
use crate::cli::diag;
use crate::cli::CliError;

/// Maximum characters of the C compiler's version banner that are printed.
const VERSION_LIMIT: usize = 120;

pub(crate) fn cmd_doctor(args: &[OsString], verbosity: Verbosity) -> Result<ExitCode, CliError> {
    let mut json = false;
    let mut verbosity = verbosity;

    for arg in args {
        let text = arg.to_string_lossy();
        if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, "doctor") {
            result?;
            continue;
        }
        match text.as_ref() {
            "--json" => json = true,
            // Color flags are accepted for symmetry with the compiler
            // commands; the report itself is plain text.
            "--no-color" => {}
            "--color" => {
                return Err(CliError::usage(
                    "tea: doctor: option '--color' requires a value (auto, always or never)",
                ))
            }
            other => {
                if let Some(value) = other.strip_prefix("--color=") {
                    match value {
                        "auto" | "always" | "never" => {}
                        invalid => {
                            return Err(CliError::usage(format!(
                                "tea: doctor: invalid value for '--color': '{invalid}' \
                                 (expected auto, always or never)"
                            )))
                        }
                    }
                } else {
                    return Err(CliError::usage(format!(
                        "tea: doctor: unexpected argument '{}'",
                        text
                    )));
                }
            }
        }
    }

    let version = env!("CARGO_PKG_VERSION");
    let target = format!("{}-{}", env::consts::ARCH, env::consts::OS);
    let workspace = env::current_dir()
        .map(|directory| directory.display().to_string())
        .unwrap_or_else(|_| String::from("."));
    let embedded = embedded_runtime::embedded();
    let embedded_cache = embedded
        .as_ref()
        .map(|runtime| embedded_runtime::cache_path(runtime.hash));
    let embedded_active = embedded_runtime_active();
    let (runtime_lib, runtime_lib_found) = runtime_lib_status();
    let runtime_lib = runtime_lib.display().to_string();
    let compiler = Compiler::detect();

    if json {
        let embedded_json = match (&embedded, &embedded_cache) {
            (Some(runtime), Some(cache)) => format!(
                "{{\"size\":{},\"compressed_size\":{},\"hash\":{},\"cache_path\":{}}}",
                runtime.size,
                runtime.compressed.len(),
                diag::json_string(runtime.hash),
                diag::json_string(&cache.display().to_string())
            ),
            _ => String::from("null"),
        };
        println!(
            "{{\"version\":{},\"target\":{},\"runtime_lib\":{},\"runtime_lib_found\":{},\
             \"embedded_runtime\":{embedded_json},\"cc\":{},\"cc_found\":{},\"workspace\":{}}}",
            diag::json_string(version),
            diag::json_string(&target),
            diag::json_string(&runtime_lib),
            runtime_lib_found,
            diag::json_string(&compiler.command),
            compiler.found,
            diag::json_string(&workspace)
        );
    } else {
        println!("tea {version} ({target})");
        match (&embedded, &embedded_cache) {
            (Some(runtime), Some(cache)) => println!(
                "embedded runtime: {} bytes, compressed to {} bytes, hash {} (cache: {})",
                runtime.size,
                runtime.compressed.len(),
                runtime.hash,
                cache.display()
            ),
            _ => println!("embedded runtime: none (built with TEA_SKIP_EMBED)"),
        }
        let state = if embedded_active {
            if runtime_lib_found {
                "embedded, extracted"
            } else {
                "embedded, extracted on the first AOT build"
            }
        } else if runtime_lib_found {
            "found"
        } else {
            "missing"
        };
        println!("runtime library: {runtime_lib} ({state})");
        if !runtime_lib_found && !embedded_active {
            println!(
                "hint: AOT builds need libhydro_runtime.a; build it with \
                 `cargo build --release -p hydro-runtime`"
            );
        }
        let version = compiler.version.as_deref().unwrap_or("not found");
        println!("C compiler: {} ({version})", compiler.command);
        println!("workspace: {workspace}");
    }

    // The JIT does not need the runtime staticlib, so availability of the C
    // compiler is the only hard requirement for a usable toolchain.
    if compiler.found {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

struct Compiler {
    command: String,
    version: Option<String>,
    found: bool,
}

impl Compiler {
    fn detect() -> Compiler {
        let command = env::var_os("CC")
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| String::from("cc"));

        let output = Command::new(&command).arg("--version").output();
        match output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                let first = stdout
                    .lines()
                    .chain(stderr.lines())
                    .map(str::trim)
                    .find(|line| !line.is_empty());
                match first {
                    Some(line) => Compiler {
                        command,
                        version: Some(truncate(line, VERSION_LIMIT)),
                        found: true,
                    },
                    None => Compiler {
                        command,
                        version: None,
                        found: output.status.success(),
                    },
                }
            }
            Err(_) => Compiler {
                command,
                version: None,
                found: false,
            },
        }
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut shortened: String = text.chars().take(limit.saturating_sub(3)).collect();
    shortened.push_str("...");
    shortened
}
