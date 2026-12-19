//! One module per `tea` subcommand, plus the helpers they share.

mod build;
mod check;
mod clean;
mod completions;
mod doctor;
mod embedded_runtime;
mod find;
mod flavors;
mod fmt;
mod gc;
mod help;
mod infuse;
mod install;
mod lint;
mod lsp;
mod lsp_complete;
mod project;
mod pytest;
mod repl;
mod run;
mod scan;
mod steep;
mod targets;
mod test;
mod update;
mod upgrade;
mod uv;

pub(crate) use self::build::{cmd_brew, cmd_build};
pub(crate) use self::check::cmd_check;
pub(crate) use self::clean::cmd_clean;
pub(crate) use self::completions::cmd_completions;
pub(crate) use self::doctor::cmd_doctor;
pub(crate) use self::find::cmd_find;
pub(crate) use self::flavors::cmd_flavors;
pub(crate) use self::fmt::cmd_fmt;
pub(crate) use self::gc::cmd_gc;
pub(crate) use self::help::{cmd_help, cmd_version};
pub(crate) use self::infuse::cmd_infuse;
pub(crate) use self::install::cmd_install;
pub(crate) use self::lint::cmd_lint;
pub(crate) use self::lsp::cmd_lsp;
pub(crate) use self::project::{cmd_init, cmd_new};
pub(crate) use self::pytest::{cmd_pytest, cmd_pytest_child};
pub(crate) use self::repl::{cmd_interpreter, cmd_repl};
pub(crate) use self::run::{cmd_run, cmd_spawn};
pub(crate) use self::steep::cmd_steep;
pub(crate) use self::test::cmd_test;
pub(crate) use self::update::cmd_update;
pub(crate) use self::upgrade::cmd_upgrade;
pub(crate) use self::uv::{cmd_add, cmd_lock, cmd_remove, cmd_sync};

use std::fs;
use std::path::Path;

use hydro_ir::SemanticsMode;

use super::diag;
use super::CliError;

/// Compile options for a command invocation.
///
/// The flag changes only the semantics mode; without an explicit `[types]`
/// mode in `hydro.toml`, Tea keeps its historical gradual typing default.
pub(crate) fn compile_options(use_hydro_semantics: bool) -> hydro_frontend::CompileOptions {
    hydro_frontend::CompileOptions {
        types: hydro_frontend::TypeMode::None,
        semantics: if use_hydro_semantics {
            SemanticsMode::HydroNative
        } else {
            SemanticsMode::PythonCompatible
        },
        ..hydro_frontend::CompileOptions::default()
    }
}

/// The semantics mode a path is compiled with: the explicit flag wins,
/// otherwise `hydro.toml` decides.
pub(crate) fn semantics_for_path(path: &Path, options: &diag::Options) -> SemanticsMode {
    if options.use_hydro_semantics {
        return SemanticsMode::HydroNative;
    }
    hydro_frontend::config::options_for_path(path)
        .map(|options| options.semantics)
        .unwrap_or_default()
}

/// The configured semantics of a project root.
pub(crate) fn project_semantics(root: &Path) -> SemanticsMode {
    hydro_frontend::config::discover(root)
        .ok()
        .flatten()
        .and_then(|discovered| discovered.config.semantics)
        .unwrap_or_default()
}

/// Compiles one source file using the explicit flag or the nearest
/// `hydro.toml` (never the old unconditional `check_file` path).
///
/// `check_file_resolved` is used whenever `hydro.toml` actually selects a mode
/// or a typing mode. A project file without those keys, and a plain file with
/// no configuration at all, keep the historical compile path byte for byte.
pub(crate) fn check_source(
    path: &Path,
    options: &diag::Options,
) -> Result<hydro_ir::Program, Vec<hydro_frontend::Diagnostic>> {
    if options.use_hydro_semantics {
        return hydro_frontend::check_file_with_options(path, &compile_options(true));
    }
    match hydro_frontend::config::discover(path) {
        Err(diagnostics) => Err(diagnostics),
        Ok(Some(discovered))
            if discovered.config.semantics.is_some() || discovered.config.types.is_some() =>
        {
            hydro_frontend::check_file_resolved(path)
        }
        Ok(_) => hydro_frontend::check_file(path),
    }
}

/// Print frontend diagnostics and turn them into an exit code 1 failure.
fn unwrap_or_report<T>(
    result: Result<T, Vec<hydro_frontend::Diagnostic>>,
    source: &str,
    file: &Path,
    verb: &str,
    options: &diag::Options,
) -> Result<T, CliError> {
    match result {
        Ok(value) => Ok(value),
        Err(diagnostics) => {
            let code = diag::report(&diagnostics, Some(source), file, verb, options);
            Err(CliError::silent(code))
        }
    }
}

fn read_source(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|error| {
        CliError::new(1, format!("tea: cannot read '{}': {error}", path.display()))
    })
}

fn exit_code(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1)
}
