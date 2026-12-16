//! `tea run`: compatibility mode that delegates to `uv run`, plus the hidden
//! `__spawn` entry point used by `multiprocessing`.
//!
//! Hydro's own engine entry point is [`super::infuse`]; `run` exists so a
//! project that is driven by uv keeps working unchanged. Every argument is
//! forwarded verbatim in the current working directory and `uv` inherits the
//! terminal, environment and exit status.

use std::env;
use std::ffi::OsString;

use super::infuse::compile_and_run_jit;
use super::uv::run_uv;
use crate::cli::args::{parse_run_args, parse_single_source, Verbosity};
use crate::cli::ui::Ui;
use crate::cli::{CliError, CliResult};

pub(crate) fn cmd_run(args: &[OsString], verbosity: Verbosity) -> CliResult {
    // A `[targets.NAME]` (or the application entry of a Hydro project) runs
    // on the Hydro engine; everything else stays a `uv run` passthrough.
    match super::targets::resolve_run("run", args, true)? {
        super::targets::Resolution::Rewritten(new) => {
            return super::infuse::cmd_infuse(&new, verbosity)
        }
        super::targets::Resolution::Unchanged => {}
    }
    if requests_hydro_semantics(args) {
        let (file, options, program_args, _interpret) = parse_run_args(args, "run", verbosity)?;
        let ui = Ui::detect(options.color, options.verbosity, options.no_ui);
        return compile_and_run_jit(&file, &options, program_args, Some(&ui));
    }
    // `uv run` accepts a file, no file, or arguments after `--`; forwarding
    // verbatim keeps all three forms working without tea parsing them.
    run_uv("run", args)
}

/// Whether `--use-hydro-semantics` appears before the source file.
///
/// Anything after the source file belongs to the program, so a same-named
/// argument there is never stolen by Tea.
fn requests_hydro_semantics(args: &[OsString]) -> bool {
    let mut positional_only = false;
    let mut index = 0;
    while index < args.len() {
        let text = args[index].to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if positional_only || text == "-" || !text.starts_with('-') {
            return false;
        }
        if text == "--use-hydro-semantics" {
            return true;
        }
        // `--color` takes the next argument; every other value-bearing option
        // uses `--name=value`, so no extra skipping is needed here.
        if text == "--color" {
            index += 1;
        }
        index += 1;
    }
    false
}

/// Hidden entry point used by `multiprocessing` spawn children.
///
/// The parent records the payload path in `HYDRO_SPAWN_PAYLOAD`; `hydro_main`
/// registers the program functions and consumes the payload before any
/// module body would run.
pub(crate) fn cmd_spawn(args: &[OsString], verbosity: Verbosity) -> CliResult {
    if env::var_os("HYDRO_SPAWN_PAYLOAD")
        .filter(|value| !value.is_empty())
        .is_none()
    {
        return Err(CliError::new(
            1,
            "tea: __spawn: HYDRO_SPAWN_PAYLOAD is not set",
        ));
    }
    let (file, options) = parse_single_source(args, "__spawn", false, verbosity)?;
    compile_and_run_jit(&file, &options, Vec::new(), None)
}
