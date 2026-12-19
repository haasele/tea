//! `tea find`: search the public API of an installed Python package.
//!
//! The tool is the Python package in `find/` (SQLite FTS5, local embeddings,
//! Textual UI). It needs CPython and third-party packages, so it is not linked
//! into this binary; tea manages it instead: the first `tea find` creates
//! `~/.local/tea/find-env` with `uv` and installs the `find/` directory of the
//! tea repository at the tag of this tea version. `tea upgrade` refreshes it
//! (`tea find --install`), and a version mismatch re-installs it lazily.
//!
//! Everything lives under `~/.local/tea` (`TEA_HOME`): `find-env/` (the tool),
//! `find/` (indexes), `embeds/` (the embedding model), `envs/` (private
//! package environments).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::cli::args::Verbosity;
use crate::cli::help::VERSION;
use crate::cli::{CliError, CliResult};

const REPOSITORY: &str = "git+https://github.com/haasele/tea";
const MARKER: &str = ".tea-find-version";

/// `~/.local/tea` (override: `TEA_HOME`).
pub(crate) fn tea_home() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("TEA_HOME") {
        return Some(PathBuf::from(home));
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("tea"))
}

fn env_dir(home: &Path) -> PathBuf {
    home.join("find-env")
}

fn binary(home: &Path) -> PathBuf {
    env_dir(home).join("bin").join("tea-find")
}

/// Whether the managed tool exists at all (used by `tea upgrade`).
pub(crate) fn installed(home: &Path) -> bool {
    binary(home).is_file()
}

/// Whether the managed tool exists and was installed by this tea version.
pub(crate) fn current(home: &Path) -> bool {
    installed(home)
        && fs::read_to_string(env_dir(home).join(MARKER)).is_ok_and(|text| text.trim() == VERSION)
}

/// Install sources to try, in order: an explicit `TEA_FIND_SOURCE`, else the tag of this
/// release and, for builds between releases, the default branch.
pub(crate) fn sources(explicit: Option<String>) -> Vec<String> {
    match explicit {
        Some(source) => vec![source],
        None => vec![
            format!("{REPOSITORY}@v{VERSION}#subdirectory=find"),
            format!("{REPOSITORY}#subdirectory=find"),
        ],
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn run_quiet(command: &mut Command) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    Err(text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("failed")
        .to_string())
}

/// (Re)installs the managed tool. Output is captured so callers may draw on stderr.
pub(crate) fn install(home: &Path) -> Result<(), CliError> {
    let uv = find_on_path("uv").ok_or_else(|| {
        CliError::new(
            1,
            "tea: find: `uv` is needed to install tea find (https://docs.astral.sh/uv/)",
        )
    })?;
    let env = env_dir(home);
    fs::create_dir_all(home).map_err(|error| {
        CliError::new(
            1,
            format!("tea: find: cannot create '{}': {error}", home.display()),
        )
    })?;
    run_quiet(
        Command::new(&uv)
            .args(["venv", "--quiet", "--allow-existing"])
            .arg(&env),
    )
    .map_err(|error| {
        CliError::new(
            1,
            format!("tea: find: cannot create its environment: {error}"),
        )
    })?;
    let python = env.join("bin").join("python");
    let mut last = String::new();
    for source in sources(std::env::var("TEA_FIND_SOURCE").ok()) {
        let mut command = Command::new(&uv);
        command
            .args(["pip", "install", "--quiet", "--upgrade", "--python"])
            .arg(&python)
            .arg(&source);
        match run_quiet(&mut command) {
            Ok(()) => {
                fs::write(env.join(MARKER), VERSION).map_err(|error| {
                    CliError::new(
                        1,
                        format!("tea: find: cannot record the installed version: {error}"),
                    )
                })?;
                return Ok(());
            }
            Err(error) => last = format!("{source}: {error}"),
        }
    }
    Err(CliError::new(
        1,
        format!("tea: find: installation failed ({last})"),
    ))
}

pub(crate) fn cmd_find(args: &[OsString], _verbosity: Verbosity) -> CliResult {
    let home = tea_home().ok_or_else(|| CliError::new(1, "tea: find: HOME is not set"))?;
    if args.first().is_some_and(|arg| arg == "--install") {
        install(&home)?;
        return Ok(ExitCode::SUCCESS);
    }
    // `TEA_FIND_BIN` runs another executable (development of the tool itself).
    let program = match std::env::var_os("TEA_FIND_BIN") {
        Some(path) => PathBuf::from(path),
        None => {
            if !current(&home) {
                eprintln!("tea: setting up tea find (one time, about a minute) ...");
                install(&home)?;
            }
            binary(&home)
        }
    };
    let status = Command::new(&program)
        .args(args)
        .status()
        .map_err(|error| {
            CliError::new(
                1,
                format!("tea: find: cannot start '{}': {error}", program.display()),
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tea-find-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_install(home: &Path, version: &str) {
        let bin = binary(home);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "").unwrap();
        fs::write(env_dir(home).join(MARKER), version).unwrap();
    }

    #[test]
    fn nothing_is_installed_in_an_empty_home() {
        let home = temp("empty");
        assert!(!installed(&home) && !current(&home));
    }

    #[test]
    fn current_requires_this_version() {
        let home = temp("version");
        fake_install(&home, "0.0.1-old");
        assert!(installed(&home) && !current(&home));
        fake_install(&home, VERSION);
        assert!(current(&home));
    }

    #[test]
    fn sources_prefer_the_release_tag_then_the_default_branch() {
        let list = sources(None);
        assert_eq!(list.len(), 2);
        assert!(
            list[0].contains(&format!("@v{VERSION}")) && list[0].ends_with("#subdirectory=find")
        );
        assert!(!list[1].contains('@'));
        assert_eq!(
            sources(Some("/src/find".into())),
            vec!["/src/find".to_string()]
        );
    }

    #[test]
    fn tea_home_honours_the_override() {
        std::env::set_var("TEA_HOME", "/custom/tea");
        assert_eq!(tea_home(), Some(PathBuf::from("/custom/tea")));
        std::env::remove_var("TEA_HOME");
    }
}
