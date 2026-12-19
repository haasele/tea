//! `tea fmt`: normalize trailing whitespace and the final newline of `.py`
//! files; `.hy` (Hydro Semantics) files additionally get the `run` keyword
//! spacing normalized (`run   a.b()` becomes `run a.b()`).
//!
//! This is deliberately not an AST formatter: indentation, spacing inside
//! lines and line breaks are preserved. Only trailing whitespace is removed
//! and the file is terminated by exactly one `\n`. Empty files stay empty.

use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

use super::scan::{collect_files, is_source_file};
use crate::cli::args::{parse_scan, Verbosity};
use crate::cli::{CliError, CliResult};

pub(crate) fn cmd_fmt(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let options = parse_scan(args, "fmt", true, false, verbosity)?;
    let files = collect_files(&options.paths, is_source_file)?;

    let mut changed = 0usize;
    let mut failures = 0usize;
    for file in &files {
        let source = match fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("tea: fmt: cannot read '{}': {error}", file.display());
                failures += 1;
                continue;
            }
        };
        let formatted = if file.extension().is_some_and(|ext| ext == "hy") {
            format_hydro_source(&source)
        } else {
            format_source(&source)
        };
        if formatted == source {
            continue;
        }
        changed += 1;
        if options.check {
            println!("would reformat {}", file.display());
            continue;
        }
        if let Err(error) = fs::write(file, &formatted) {
            eprintln!("tea: fmt: cannot write '{}': {error}", file.display());
            failures += 1;
            continue;
        }
        if !options.diagnostics.verbosity.is_quiet() {
            println!("formatted {}", file.display());
        }
    }

    if options.check && changed > 0 {
        eprintln!("tea: fmt: {changed} file(s) need formatting");
    }
    if (changed > 0 && options.check) || failures > 0 {
        return Err(CliError::silent(1));
    }
    Ok(ExitCode::SUCCESS)
}

/// `format_source` plus Hydro syntax: a statement-leading or expression `run`
/// keyword is followed by exactly one space (never inside strings or comments).
pub(crate) fn format_hydro_source(source: &str) -> String {
    let base = format_source(source);
    let mut out = String::with_capacity(base.len());
    for line in base.lines() {
        out.push_str(&normalize_run(line));
        out.push('\n');
    }
    out
}

fn normalize_run(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let bytes: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            result.push(c);
            if c == '\\' && i + 1 < bytes.len() {
                result.push(bytes[i + 1]);
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            result.push(c);
        } else if c == '#' {
            result.extend(&bytes[i..]);
            break;
        } else if c == 'r'
            && bytes[i..].starts_with(&['r', 'u', 'n', ' ', ' '])
            && (i == 0 || !(bytes[i - 1].is_alphanumeric() || bytes[i - 1] == '_'))
        {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j] == ' ' {
                j += 1;
            }
            if j < bytes.len() && (bytes[j].is_alphabetic() || bytes[j] == '_') {
                result.push_str("run ");
                i = j;
                continue;
            }
            result.push(c);
        } else {
            result.push(c);
        }
        i += 1;
    }
    result
}

/// Removes trailing whitespace from every line and keeps exactly one final
/// newline. Empty input stays empty.
pub(crate) fn format_source(source: &str) -> String {
    if source.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(source.len() + 1);
    for line in source.lines() {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod hydro_tests {
    use super::*;

    #[test]
    fn run_spacing_is_normalised_outside_strings() {
        let src = "x = run   a.b(1)  \nrun  go():\n    pass\ny = \"run   keep\"  # run   keep\nrunner  = 1\n";
        assert_eq!(
            format_hydro_source(src),
            "x = run a.b(1)\nrun go():\n    pass\ny = \"run   keep\"  # run   keep\nrunner  = 1\n"
        );
    }
}

