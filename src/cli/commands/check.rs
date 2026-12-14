//! `tea check`: parse and type-check a source file without running it.

use std::ffi::OsString;
use std::process::ExitCode;

use super::{check_source, read_source, unwrap_or_report};
use crate::cli::args::{parse_single_source, Verbosity};
use crate::cli::CliResult;

pub(crate) fn cmd_check(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let (file, options) = parse_single_source(args, "check", true, verbosity)?;
    let source = read_source(&file)?;
    let _program = unwrap_or_report(
        check_source(&file, &options),
        &source,
        &file,
        "check",
        &options,
    )?;
    Ok(ExitCode::SUCCESS)
}
