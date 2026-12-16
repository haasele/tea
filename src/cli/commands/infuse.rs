//! `tea infuse`: compile a Python source with the Hydro JIT (or the IR
//! tree-walk interpreter) and run it.
//!
//! This is the original engine entry point. `tea run` is the uv compatibility
//! mode and never reaches this module.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use super::{check_source, exit_code, read_source, unwrap_or_report};
use crate::cli::args::{parse_run_args, Verbosity};
use crate::cli::diag;
use crate::cli::ui::progress::Phase;
use crate::cli::ui::render::{JitBanner, JitFooter};
use crate::cli::ui::stats::ProgramStats;
use crate::cli::ui::{self, Ui};
use crate::cli::{CliError, CliResult};

pub(crate) fn cmd_infuse(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let resolved;
    let args = match super::targets::resolve_run("infuse", args, false)? {
        super::targets::Resolution::Rewritten(new) => {
            resolved = new;
            &resolved[..]
        }
        super::targets::Resolution::Unchanged => args,
    };
    let (file, options, program_args, interpret) = parse_run_args(args, "infuse", verbosity)?;
    if interpret {
        return compile_and_run_interpreted(&file, &options, program_args);
    }
    let ui = Ui::detect(options.color, options.verbosity, options.no_ui);
    compile_and_run_jit(&file, &options, program_args, Some(&ui))
}

/// Compiles and JIT-executes one source file, recording its canonical path so
/// a spawned child can recompile the same program.
///
/// `ui` is `None` for internal entry points such as `__spawn`, whose stderr is
/// not a user-facing terminal.
pub(crate) fn compile_and_run_jit(
    file: &Path,
    options: &diag::Options,
    program_args: Vec<String>,
    ui: Option<&Ui>,
) -> CliResult {
    let started = Instant::now();
    let mut progress = ui
        .filter(|ui| ui.enabled())
        .map(|ui| ui.progress(ui::JIT_SPINNER_DELAY));
    let source = read_source(file)?;
    if let Some(progress) = progress.as_mut() {
        progress.begin(Phase::Frontend);
    }
    let frontend_start = Instant::now();
    let program_result = check_source(file, options);
    let frontend = frontend_start.elapsed();
    if program_result.is_err() {
        if let Some(progress) = progress.as_mut() {
            progress.finish();
        }
    }
    let program = unwrap_or_report(program_result, &source, file, "compile", options)?;
    if let Some(progress) = progress.as_mut() {
        progress.finish();
    }

    if let Some(ui) = ui.filter(|ui| ui.enabled()) {
        let stats = ProgramStats::compute(&program);
        ui.print_banner(&JitBanner {
            file: &file.display().to_string(),
            compile: frontend,
            stats,
            gc: &ui::gc_description(),
            threads: 1,
            features: &ui::runtime_features(),
        });
    }

    install_entry(file, program_args);
    let jit_start = Instant::now();
    let code = hydro_codegen::run_jit(&program);
    let run = jit_start.elapsed();
    if options.verbosity.is_verbose() {
        eprintln!("tea: infuse: frontend {:.1} ms", millis(frontend));
        eprintln!("tea: infuse: jit {:.1} ms", millis(run));
    }
    let code =
        code.map_err(|error| CliError::new(2, format!("tea: internal codegen error: {error}")))?;

    if let Some(ui) = ui.filter(|ui| ui.enabled()) {
        if options.stats || env_flag("TEA_STATS") {
            let gc = hydro_runtime::gc_stats();
            ui.print_footer(&JitFooter {
                wall: started.elapsed(),
                run,
                peak_rss: crate::cli::ui::stats::peak_rss_bytes(),
                gc_collections: gc.collections,
                live_objects: gc.live_objects,
            });
        }
    }
    Ok(ExitCode::from(exit_code(code)))
}

/// `TEA_STATS`-style switch: set and not explicitly off.
fn env_flag(name: &str) -> bool {
    env::var(name)
        .map(|value| {
            let value = value.trim();
            !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
        })
        .unwrap_or(false)
}

/// Records the canonical source path and argv before the program starts.
///
/// A relative path would break when a spawned child runs from another
/// directory; canonicalization also matches the source location used by
/// diagnostics.
fn install_entry(file: &Path, program_args: Vec<String>) {
    let canonical = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    hydro_runtime::set_jit_source(canonical);
    hydro_runtime::set_argv(file.display().to_string(), program_args);
}

fn millis(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Compiles the frontend IR and executes it with the tree-walk interpreter
/// (`tea infuse --interpret`).
///
/// The runtime is initialised exactly once, source/argv are installed like the
/// JIT path does, module initializers run in dependency order and the module
/// body follows. An uncaught exception is printed by the runtime's regular
/// traceback path and becomes the process exit code.
fn compile_and_run_interpreted(
    file: &Path,
    options: &diag::Options,
    program_args: Vec<String>,
) -> CliResult {
    let source = read_source(file)?;
    let frontend_start = Instant::now();
    let program = unwrap_or_report(
        check_source(file, options),
        &source,
        file,
        "compile",
        options,
    )?;
    let frontend = frontend_start.elapsed();

    install_entry(file, program_args);

    hydro_runtime::abi::hydro_runtime_init();
    let source_name = program.source_name.clone();
    hydro_runtime::abi::hydro_set_file(source_name.as_ptr(), source_name.len());

    let mut interp = hydro_interp::Interp::new("__main__");
    let id = interp.add_program(Arc::new(program));

    let interpret_start = Instant::now();
    let completed = interp.run(&id);
    if options.verbosity.is_verbose() {
        eprintln!("tea: infuse: frontend {:.1} ms", millis(frontend));
        eprintln!(
            "tea: infuse: interpret {:.1} ms",
            millis(interpret_start.elapsed())
        );
    }
    if completed {
        return Ok(ExitCode::from(0));
    }
    let code = hydro_runtime::abi::hydro_uncaught() as i32;
    Ok(ExitCode::from(exit_code(code)))
}
