//! `tea update`: re-resolve the project lockfile with uv and sync it.
//!
//! `tea update [PACKAGE...]` runs `uv lock --upgrade` (or one
//! `--upgrade-package <PACKAGE>` per named package), reports the version
//! changes parsed from `uv.lock`, and then syncs the environment like
//! `tea sync`. `--dry-run` restores the previous lockfile after reporting the
//! diff; `--no-sync` stops after the lockfile is rewritten.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::args::{parse_update, UpdateOptions, Verbosity};
use crate::cli::commands::uv::uv_program;
use crate::cli::{CliError, CliResult};

pub(crate) fn cmd_update(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let options = parse_update(args, verbosity)?;
    let root = find_project_root()?;
    let lock_path = root.join("uv.lock");
    let before = fs::read(&lock_path).ok();

    let lock_args = lock_arguments(&options);
    let status = run_uv_in(&root, &lock_args);
    let after = fs::read(&lock_path).ok();
    let changes = diff_locks(before.as_deref(), after.as_deref());

    // A dry run never leaves the resolved lockfile behind, even when uv fails.
    if options.dry_run {
        restore_lock(&lock_path, before.as_deref());
    }

    let status = status?;
    if status != 0 {
        return Err(CliError::silent(exit_code(status)));
    }

    report_changes(&changes, options.verbosity);
    if options.dry_run || options.no_sync {
        return Ok(ExitCode::SUCCESS);
    }

    let status = run_uv_in(&root, &[String::from("sync")])?;
    if status != 0 {
        return Err(CliError::silent(exit_code(status)));
    }
    Ok(ExitCode::SUCCESS)
}

/// The arguments passed to `uv lock`.
fn lock_arguments(options: &UpdateOptions) -> Vec<String> {
    let mut arguments = vec![String::from("lock")];
    if options.packages.is_empty() {
        arguments.push(String::from("--upgrade"));
    } else {
        for package in &options.packages {
            arguments.push(String::from("--upgrade-package"));
            arguments.push(package.clone());
        }
    }
    arguments
}

/// Finds the project root by walking up from the current directory.
///
/// uv treats the nearest `pyproject.toml` as the project; resolving the same
/// root here keeps `uv lock` and the lockfile diff in one directory.
fn find_project_root() -> Result<PathBuf, CliError> {
    let start = env::current_dir().map_err(|error| {
        CliError::new(
            2,
            format!("tea: update: cannot read the current directory: {error}"),
        )
    })?;
    let mut directory = start.as_path();
    loop {
        if directory.join("pyproject.toml").is_file() {
            return Ok(directory.to_path_buf());
        }
        match directory.parent() {
            Some(parent) => directory = parent,
            None => break,
        }
    }
    Err(CliError::new(
        2,
        format!(
            "tea: update: no project found in '{}' or its parents\n\
             hint: create one with `tea init` or run this inside a project",
            start.display()
        ),
    ))
}

/// Runs `uv` with `arguments` in `directory`.
fn run_uv_in(directory: &Path, arguments: &[String]) -> Result<i32, CliError> {
    let program = uv_program();
    let status = Command::new(&program)
        .args(arguments)
        .current_dir(directory)
        .status()
        .map_err(|error| {
            CliError::new(
                2,
                format!(
                    "tea: update: cannot run '{}': {error}\n\
                     tea: install uv or set TEA_UV to the uv executable",
                    program.to_string_lossy()
                ),
            )
        })?;
    match status.code() {
        Some(code) => Ok(code),
        None => Err(CliError::new(
            1,
            String::from("tea: update: uv terminated by a signal"),
        )),
    }
}

fn exit_code(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1)
}

/// Puts the lockfile back into its pre-run state.
fn restore_lock(path: &Path, before: Option<&[u8]>) {
    match before {
        Some(bytes) => {
            let _ = fs::write(path, bytes);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

fn report_changes(changes: &[String], verbosity: Verbosity) {
    if verbosity.is_quiet() {
        return;
    }
    if changes.is_empty() {
        println!("No dependency changes.");
        return;
    }
    for change in changes {
        println!("{change}");
    }
}

/// Parses the `name`/`version` pairs of every `[[package]]` block.
fn parse_lock_versions(text: &str) -> BTreeMap<String, String> {
    let mut versions = BTreeMap::new();
    let mut in_package = false;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;

    let mut flush = |name: &mut Option<String>, version: &mut Option<String>| {
        if let (Some(name), Some(version)) = (name.take(), version.take()) {
            versions.insert(name, version);
        }
    };

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "[[package]]" {
            if in_package {
                flush(&mut name, &mut version);
            }
            in_package = true;
            name = None;
            version = None;
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("name = ") {
            name = Some(unquote(value));
        } else if let Some(value) = trimmed.strip_prefix("version = ") {
            version = Some(unquote(value));
        }
    }
    if in_package {
        flush(&mut name, &mut version);
    }
    versions
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
        .to_string()
}

/// Compares the package versions of two lockfiles.
fn diff_locks(before: Option<&[u8]>, after: Option<&[u8]>) -> Vec<String> {
    let before = before
        .map(|bytes| parse_lock_versions(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default();
    let after = after
        .map(|bytes| parse_lock_versions(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default();

    let mut changes = Vec::new();
    for (name, new) in &after {
        match before.get(name) {
            Some(old) if old != new => changes.push(format!("Updated {name} {old} -> {new}")),
            None => changes.push(format!("Added {name} {new}")),
            _ => {}
        }
    }
    for (name, old) in &before {
        if !after.contains_key(name) {
            changes.push(format!("Removed {name} {old}"));
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_package_names_and_versions() {
        let lock = "version = 1\n\n[[package]]\nname = \"alpha\"\nversion = \"1.2.3\"\n\n\
                    [[package]]\nname = \"beta\"\nversion = \"0.1.0\"\n";
        let versions = parse_lock_versions(lock);
        assert_eq!(versions.get("alpha"), Some(&String::from("1.2.3")));
        assert_eq!(versions.get("beta"), Some(&String::from("0.1.0")));
    }

    #[test]
    fn reports_added_updated_and_removed_packages() {
        let before = b"[[package]]\nname = \"kept\"\nversion = \"1.0.0\"\n\
                       [[package]]\nname = \"moved\"\nversion = \"1.0.0\"\n\
                       [[package]]\nname = \"gone\"\nversion = \"2.0.0\"\n";
        let after = b"[[package]]\nname = \"kept\"\nversion = \"1.0.0\"\n\
                      [[package]]\nname = \"moved\"\nversion = \"1.1.0\"\n\
                      [[package]]\nname = \"added\"\nversion = \"3.0.0\"\n";
        let changes = diff_locks(Some(before), Some(after));
        assert_eq!(
            changes,
            vec![
                String::from("Added added 3.0.0"),
                String::from("Updated moved 1.0.0 -> 1.1.0"),
                String::from("Removed gone 2.0.0"),
            ]
        );
    }

    #[test]
    fn builds_upgrade_arguments_for_all_and_named_packages() {
        let all = UpdateOptions {
            packages: Vec::new(),
            dry_run: false,
            no_sync: false,
            verbosity: Verbosity::Normal,
        };
        assert_eq!(lock_arguments(&all), ["lock", "--upgrade"]);

        let named = UpdateOptions {
            packages: vec![String::from("alpha"), String::from("beta")],
            dry_run: false,
            no_sync: false,
            verbosity: Verbosity::Normal,
        };
        assert_eq!(
            lock_arguments(&named),
            [
                "lock",
                "--upgrade-package",
                "alpha",
                "--upgrade-package",
                "beta",
            ]
        );
    }
}
