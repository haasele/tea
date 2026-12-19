//! Named targets from `hydro.toml` (`[targets.NAME]`) and the default entry
//! point (`[app] entry`) for `tea infuse`, `tea run` and `tea brew`.
//!
//! The arguments are rewritten before the normal parsers see them, so every
//! existing form (`tea infuse file.py`, `tea brew -o out`) keeps working:
//!
//! * `tea infuse dev` / `tea run dev`: `dev` is a target (and not a file) and
//!   runs its entry with its `args`.
//! * `tea brew release`: builds the target, honouring `output` and `args`.
//! * `tea infuse` / `tea run` without a source: the `default` target, else
//!   `[app] entry`. `tea run` falls back to `uv run` outside a Hydro project.
//!
//! A real file or path always wins over a target of the same name.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hydro_frontend::config::{discover, DiscoveredConfig};
use hydro_frontend::TargetMode;

use crate::cli::CliError;

/// The result of looking at the arguments of `infuse`, `run` or `brew`.
pub(crate) enum Resolution {
    /// Not a target: use the arguments unchanged.
    Unchanged,
    /// Use these arguments instead.
    Rewritten(Vec<OsString>),
}

/// Loads the nearest `hydro.toml` from the working directory, if any.
fn project() -> Result<Option<DiscoveredConfig>, CliError> {
    let current = std::env::current_dir().map_err(|error| {
        CliError::new(
            2,
            format!("tea: cannot read the working directory: {error}"),
        )
    })?;
    discover(&current).map_err(|diagnostics| {
        let first = diagnostics
            .first()
            .map(|d| format!("{}:{}: {}", d.file, d.line, d.message))
            .unwrap_or_else(|| "invalid hydro.toml".to_string());
        CliError::new(1, format!("tea: {first}"))
    })
}

/// Index of the first positional argument, skipping flags (and the value of
/// `--color`). Everything after `--` is positional.
fn first_positional(args: &[OsString]) -> Option<usize> {
    let mut index = 0;
    while index < args.len() {
        let text = args[index].to_string_lossy();
        if text == "--" {
            return (index + 1 < args.len()).then_some(index + 1);
        }
        if text == "--color" || text == "-o" || text == "--output" {
            index += 2;
            continue;
        }
        if text.starts_with('-') && text != "-" {
            index += 1;
            continue;
        }
        return Some(index);
    }
    None
}

fn looks_like_path(text: &str) -> bool {
    text.contains('/')
        || text.contains('\\')
        || text.ends_with(".py")
        || text.ends_with(".hy")
        || Path::new(text).exists()
}

/// Turns an entry (`executors.main` or a relative `.py` path) into a file.
fn entry_file(root: &Path, entry: &str) -> Result<PathBuf, CliError> {
    let candidate = if entry.ends_with(".py") || entry.ends_with(".hy") || entry.contains('/') {
        root.join(entry)
    } else {
        let relative: PathBuf = entry.split('.').collect();
        let candidates = [
            root.join(&relative).with_extension("hy"),
            root.join(&relative).join("__init__.hy"),
            root.join(&relative).with_extension("py"),
            root.join(&relative).join("__init__.py"),
        ];
        candidates
            .iter()
            .find(|path| path.is_file())
            .cloned()
            .unwrap_or_else(|| root.join(&relative).join("__init__.py"))
    };
    if candidate.is_file() {
        Ok(candidate)
    } else {
        Err(CliError::new(
            1,
            format!(
                "tea: entry '{entry}' does not exist ({})",
                candidate.display()
            ),
        ))
    }
}

/// Resolves `tea infuse`/`tea run` arguments. `uv_fallback` is true for
/// `run`, where an unknown first word belongs to `uv run`.
pub(crate) fn resolve_run(
    command: &str,
    args: &[OsString],
    uv_fallback: bool,
) -> Result<Resolution, CliError> {
    let position = first_positional(args);
    if let Some(index) = position {
        let name = args[index].to_string_lossy().into_owned();
        if looks_like_path(&name) {
            return Ok(Resolution::Unchanged);
        }
        let Some(found) = project()? else {
            return Ok(Resolution::Unchanged);
        };
        let Some(target) = found.config.target(&name) else {
            return Ok(Resolution::Unchanged);
        };
        if target.mode == Some(TargetMode::Brew) {
            return Err(CliError::usage(format!(
                "tea: {command}: target '{name}' is a brew target; run `tea brew {name}`"
            )));
        }
        let entry = target
            .entry
            .clone()
            .or_else(|| found.config.app_entry.clone())
            .ok_or_else(|| {
                CliError::usage(format!(
                    "tea: {command}: target '{name}' has no entry and hydro.toml has no [app] entry"
                ))
            })?;
        let file = entry_file(&found.root, &entry)?;
        let mut rewritten: Vec<OsString> = args[..index].to_vec();
        rewritten.push(file.into_os_string());
        rewritten.extend(target.args.iter().map(OsString::from));
        rewritten.extend_from_slice(&args[index + 1..]);
        return Ok(Resolution::Rewritten(rewritten));
    }
    // No source file given: the default target or `[app] entry`.
    let Some(found) = project()? else {
        return Ok(Resolution::Unchanged);
    };
    let default = found.config.target("default");
    let entry = default
        .and_then(|t| t.entry.clone())
        .or_else(|| found.config.app_entry.clone());
    let Some(entry) = entry else {
        return Ok(Resolution::Unchanged);
    };
    if uv_fallback && found.config.semantics.is_none() {
        return Ok(Resolution::Unchanged);
    }
    let file = entry_file(&found.root, &entry)?;
    let mut rewritten: Vec<OsString> = args.to_vec();
    rewritten.push(file.into_os_string());
    if let Some(target) = default {
        rewritten.extend(target.args.iter().map(OsString::from));
    }
    Ok(Resolution::Rewritten(rewritten))
}

/// Resolves `tea brew <target>`.
pub(crate) fn resolve_brew(args: &[OsString]) -> Result<Resolution, CliError> {
    let Some(index) = first_positional(args) else {
        return Ok(Resolution::Unchanged);
    };
    let name = args[index].to_string_lossy().into_owned();
    if looks_like_path(&name) {
        return Ok(Resolution::Unchanged);
    }
    let Some(found) = project()? else {
        return Ok(Resolution::Unchanged);
    };
    let Some(target) = found.config.target(&name) else {
        return Ok(Resolution::Unchanged);
    };
    if target.mode == Some(TargetMode::Infuse) {
        return Err(CliError::usage(format!(
            "tea: brew: target '{name}' is an infuse target; run `tea infuse {name}`"
        )));
    }
    let mut rewritten: Vec<OsString> = args[..index].to_vec();
    rewritten.extend(target.args.iter().map(OsString::from));
    let has_output = args
        .iter()
        .any(|a| matches!(a.to_string_lossy().as_ref(), "-o" | "--output"));
    if let (Some(output), false) = (&target.output, has_output) {
        rewritten.push(OsString::from("-o"));
        rewritten.push(found.root.join(output).into_os_string());
    }
    // The application entry builds the whole project; another entry is built
    // as a single file.
    if let Some(entry) = &target.entry {
        if found.config.app_entry.as_deref() != Some(entry.as_str()) {
            rewritten.push(entry_file(&found.root, entry)?.into_os_string());
        }
    }
    rewritten.extend_from_slice(&args[index + 1..]);
    Ok(Resolution::Rewritten(rewritten))
}
