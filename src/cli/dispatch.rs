//! Mapping of the first command-line argument to a subcommand.

use std::ffi::OsString;

use super::args::{self, GlobalOptions};
use super::commands::{
    cmd_add, cmd_brew, cmd_build, cmd_check, cmd_clean, cmd_completions, cmd_doctor, cmd_find,
    cmd_flavors, cmd_fmt, cmd_gc, cmd_help, cmd_infuse, cmd_init, cmd_install, cmd_interpreter,
    cmd_lint, cmd_lock, cmd_lsp, cmd_new, cmd_pytest, cmd_pytest_child, cmd_remove, cmd_repl,
    cmd_run, cmd_spawn, cmd_steep, cmd_sync, cmd_test, cmd_update, cmd_upgrade, cmd_version,
};
use super::{diag, CliError, CliResult};

pub(crate) fn dispatch(args: &[OsString]) -> CliResult {
    let (global, args) = match args::parse_global(args) {
        Ok(parsed) => parsed,
        Err(error) => return Err(error.with_usage(diag::ColorMode::Auto)),
    };
    match dispatch_parsed(global, &args) {
        Ok(code) => Ok(code),
        Err(error) => Err(error.with_usage(global.color)),
    }
}

fn dispatch_parsed(global: GlobalOptions, args: &[OsString]) -> CliResult {
    // `tea -c <code>` and `tea -i [...]` are interpreter entry points, not
    // subcommands: they are recognized before the command name is looked up.
    if let Some(request) = args::parse_interpreter_entry(args, global.verbosity)? {
        return cmd_interpreter(request);
    }
    let Some(command) = args.first() else {
        return Err(CliError::no_command(global.color));
    };
    let command = command.to_string_lossy();
    if matches!(command.as_ref(), "help" | "--help" | "-h") {
        return cmd_help(&args[1..], global);
    }
    if matches!(command.as_ref(), "--version" | "-V") {
        return cmd_version(&args[1..], global.verbosity);
    }
    // `tea <command> --help` shows the command page. The flag is only
    // recognized before the first positional argument, so it is never stolen
    // from a program's own arguments.
    if !command.starts_with("__")
        && command != "lsp"
        && command != "find"
        && help_requested(&args[1..])
    {
        return cmd_help(&args[..1], global);
    }
    // Commands that compile or execute a program see the project's `.venv`.
    if matches!(
        command.as_ref(),
        "infuse" | "check" | "repl" | "gc" | "build" | "brew" | "steep" | "test" | "pytest"
    ) {
        super::venv::adopt_project_venv(&args[1..]);
    }
    match command.as_ref() {
        "new" => cmd_new(&args[1..], global.verbosity),
        "init" => cmd_init(&args[1..], global.verbosity),
        "check" => cmd_check(&args[1..], global.verbosity),
        // `run` is the uv compatibility mode; `infuse` is the Hydro engine.
        "run" => cmd_run(&args[1..], global.verbosity),
        "infuse" => cmd_infuse(&args[1..], global.verbosity),
        "repl" => cmd_repl(&args[1..], global.verbosity),
        "gc" => cmd_gc(&args[1..], global.verbosity),
        "build" => cmd_build(&args[1..], global.verbosity),
        "brew" => cmd_brew(&args[1..], global.verbosity),
        "steep" => cmd_steep(&args[1..], global.verbosity),
        "flavors" => cmd_flavors(&args[1..], global.verbosity),
        "test" => cmd_test(&args[1..], global.verbosity),
        "pytest" => cmd_pytest(&args[1..], global.verbosity),
        // Internal entry point used by `tea pytest` for one isolated file.
        "__pytest" => cmd_pytest_child(&args[1..], global.verbosity),
        "fmt" => cmd_fmt(&args[1..], global.verbosity),
        "install" => cmd_install(&args[1..], global.verbosity),
        "lint" => cmd_lint(&args[1..], global.verbosity),
        "clean" => cmd_clean(&args[1..], global.verbosity),
        "add" => cmd_add(&args[1..]),
        "remove" => cmd_remove(&args[1..]),
        "sync" => cmd_sync(&args[1..]),
        "lock" => cmd_lock(&args[1..]),
        "update" => cmd_update(&args[1..], global.verbosity),
        "upgrade" => cmd_upgrade(&args[1..], global.verbosity),
        // Internal entry point for `multiprocessing` spawn children. Not
        // listed in the help output.
        "__spawn" => cmd_spawn(&args[1..], global.verbosity),
        // Language server for editors (Zed); not listed in the help output.
        "lsp" => cmd_lsp(&args[1..], global.verbosity),
        "find" => cmd_find(&args[1..], global.verbosity),
        "doctor" => cmd_doctor(&args[1..], global.verbosity),
        "completions" => cmd_completions(&args[1..]),
        _ => Err(CliError::usage(format!("tea: unknown command '{command}'"))),
    }
}

/// Whether `--help`/`-h` appears before the first positional argument.
fn help_requested(args: &[OsString]) -> bool {
    for arg in args {
        let text = arg.to_string_lossy();
        if text == "--" {
            return false;
        }
        if text == "--help" || text == "-h" {
            return true;
        }
        if !text.starts_with('-') || text == "-" {
            return false;
        }
    }
    false
}
