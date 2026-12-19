//! `tea find`: search the public API of an installed Python package.
//!
//! The tool itself is the Python package in `find/` (SQLite FTS5 plus local
//! embeddings and a Textual UI). It needs CPython and third-party Python
//! packages, so it is not linked into this binary: `tea find` runs the
//! `tea-find` executable when it is on `PATH`, otherwise it runs it through
//! `uv tool run` from `TEA_FIND_SOURCE` (default: the `find/` directory of the
//! tea repository).

use std::ffi::OsString;
use std::process::{Command, ExitCode};

use crate::cli::args::Verbosity;
use crate::cli::{CliError, CliResult};

const DEFAULT_SOURCE: &str = "git+https://github.com/haasele/tea#subdirectory=find";

/// What to execute: program and leading arguments (the user's arguments follow).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Launch {
    pub program: OsString,
    pub prefix: Vec<OsString>,
}

pub(crate) fn plan(
    on_path: Option<OsString>,
    uv: Option<OsString>,
    source: Option<String>,
) -> Result<Launch, CliError> {
    if let Some(program) = on_path {
        return Ok(Launch {
            program,
            prefix: Vec::new(),
        });
    }
    let Some(uv) = uv else {
        return Err(CliError::new(
            1,
            "tea: find: neither `tea-find` nor `uv` was found on PATH\n\
             hint: install it with `uv tool install \"git+https://github.com/haasele/tea#subdirectory=find\"`",
        ));
    };
    let source = source.unwrap_or_else(|| DEFAULT_SOURCE.to_string());
    Ok(Launch {
        program: uv,
        prefix: ["tool", "run", "--from", source.as_str(), "tea-find"]
            .iter()
            .map(OsString::from)
            .collect(),
    })
}

fn find_on_path(name: &str) -> Option<OsString> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .map(OsString::from)
}

pub(crate) fn cmd_find(args: &[OsString], _verbosity: Verbosity) -> CliResult {
    let launch = plan(
        find_on_path("tea-find"),
        find_on_path("uv"),
        std::env::var("TEA_FIND_SOURCE").ok(),
    )?;
    let status = Command::new(&launch.program)
        .args(&launch.prefix)
        .args(args)
        .status()
        .map_err(|error| {
            CliError::new(
                1,
                format!(
                    "tea: find: cannot start '{}': {error}",
                    launch.program.to_string_lossy()
                ),
            )
        })?;
    Ok(match status.code() {
        Some(code) => ExitCode::from(code.clamp(0, 255) as u8),
        None => ExitCode::from(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_tea_find_wins() {
        let launch = plan(Some("/bin/tea-find".into()), Some("/bin/uv".into()), None).unwrap();
        assert_eq!(
            launch,
            Launch {
                program: "/bin/tea-find".into(),
                prefix: vec![]
            }
        );
    }

    #[test]
    fn without_it_uv_runs_the_default_source() {
        let launch = plan(None, Some("/bin/uv".into()), None).unwrap();
        assert_eq!(launch.program, OsString::from("/bin/uv"));
        assert_eq!(launch.prefix.last().unwrap(), "tea-find");
        assert!(launch
            .prefix
            .iter()
            .any(|a| a.to_string_lossy().contains("subdirectory=find")));
    }

    #[test]
    fn the_source_can_be_overridden() {
        let launch = plan(None, Some("uv".into()), Some("/src/find".into())).unwrap();
        assert!(launch.prefix.iter().any(|a| a == "/src/find"));
    }

    #[test]
    fn neither_tool_gives_an_actionable_error() {
        let error = plan(None, None, None).unwrap_err();
        assert!(error
            .message
            .as_deref()
            .unwrap_or("")
            .contains("uv tool install"));
    }
}
