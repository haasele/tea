//! `tea help` and `tea --version`.

use std::env;
use std::ffi::OsString;
use std::process::ExitCode;

use crate::cli::args::{apply_verbosity, parse_color_value, GlobalOptions, Verbosity};
use crate::cli::diag::ColorMode;
use crate::cli::help;
use crate::cli::{CliError, CliResult};

/// `tea help [<command> | --all] [--color=<WHEN>]`.
pub(crate) fn cmd_help(args: &[OsString], global: GlobalOptions) -> CliResult {
    let mut color = global.color;
    let mut all = false;
    let mut topic: Option<String> = None;
    let mut index = 0;

    while index < args.len() {
        let text = args[index].to_string_lossy();
        index += 1;
        match text.as_ref() {
            "--all" => all = true,
            "-h" | "--help" => {}
            "--no-color" => color = ColorMode::Never,
            "--color" => {
                let value = args.get(index).ok_or_else(|| {
                    CliError::usage(
                        "tea: help: option '--color' requires a value (auto, always or never)",
                    )
                })?;
                color = parse_color_value(&value.to_string_lossy())?;
                index += 1;
            }
            other => {
                if let Some(value) = other.strip_prefix("--color=") {
                    color = parse_color_value(value)?;
                } else if other.starts_with('-') && other != "-" {
                    return Err(CliError::usage(format!(
                        "tea: help: unsupported option '{other}'"
                    )));
                } else if topic.is_some() {
                    return Err(CliError::usage(format!(
                        "tea: help: unexpected argument '{other}'"
                    )));
                } else {
                    topic = Some(other.to_string());
                }
            }
        }
    }

    let width = help::terminal_width();
    let colored = color.use_color_on_stdout();

    if all {
        print!("{}", help::render_all(colored, width));
        return Ok(ExitCode::SUCCESS);
    }

    let Some(topic) = topic else {
        print!("{}", help::render_overview(colored, width));
        return Ok(ExitCode::SUCCESS);
    };

    let Some(command) = help::find_command(&topic) else {
        return Err(CliError::usage(format!(
            "tea: help: unknown command '{topic}'"
        )));
    };
    print!("{}", help::render_command(command, colored, width));
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn cmd_version(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let mut verbosity = verbosity;
    for extra in args {
        let text = extra.to_string_lossy();
        if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, "version") {
            result?;
            continue;
        }
        return Err(CliError::usage(format!(
            "tea: version: unexpected argument '{text}'"
        )));
    }

    let version = env!("CARGO_PKG_VERSION");
    println!("tea {version}");
    if !verbosity.is_verbose() {
        return Ok(ExitCode::SUCCESS);
    }

    // The runtime is built from this workspace, so its package version is the
    // workspace version; there is no separate `hydro_runtime::VERSION` constant.
    println!("target: {}-{}", env::consts::ARCH, env::consts::OS);
    println!("backend: Cranelift");
    println!("runtime: workspace {version}");
    println!(
        "python: {} compatibility target (ABI {})",
        hydro_ir::PYTHON_VERSION_STRING,
        hydro_ir::PYTHON_ABI_TAG
    );
    Ok(ExitCode::SUCCESS)
}
