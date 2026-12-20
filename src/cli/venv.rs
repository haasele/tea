//! The project's own virtual environment.
//!
//! `uv venv`/`uv sync` create `.venv` next to `pyproject.toml`. Hydro finds
//! installed packages through `VIRTUAL_ENV`, so a command that executes or
//! compiles a program adopts the nearest `.venv` above the program (or, without
//! a program argument, above the working directory) when no environment is
//! active. An activated environment always wins.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The nearest `.venv` (a directory with `pyvenv.cfg`) at or above `start`.
pub(crate) fn nearest_venv(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    start
        .ancestors()
        .map(|dir| dir.join(".venv"))
        .find(|venv| venv.join("pyvenv.cfg").is_file())
}

/// Where to start looking: the directory of the first argument that is an
/// existing `.py`/`.hy` file, else the working directory.
pub(crate) fn search_start(args: &[OsString]) -> PathBuf {
    for arg in args {
        let path = Path::new(arg);
        let is_source = path
            .extension()
            .is_some_and(|extension| extension == "py" || extension == "hy");
        if is_source && path.is_file() {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                return parent.to_path_buf();
            }
            break;
        }
    }
    PathBuf::from(".")
}

/// Sets `VIRTUAL_ENV` to the project's `.venv` unless an environment is active.
pub(crate) fn adopt_project_venv(args: &[OsString]) {
    if std::env::var_os("VIRTUAL_ENV").is_some_and(|value| !value.is_empty()) {
        return;
    }
    if let Some(venv) = nearest_venv(&search_start(args)) {
        std::env::set_var("VIRTUAL_ENV", venv);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tea-venv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    #[test]
    fn finds_the_venv_above_a_nested_directory() {
        let root = temp("nested");
        std::fs::create_dir_all(root.join(".venv")).unwrap();
        std::fs::write(root.join(".venv/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        let nested = root.join("composables/deep");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(nearest_venv(&nested), Some(root.join(".venv")));
    }

    #[test]
    fn a_directory_without_pyvenv_cfg_is_not_an_environment() {
        let root = temp("plain");
        std::fs::create_dir_all(root.join(".venv/lib")).unwrap();
        assert_eq!(nearest_venv(&root), None);
    }

    #[test]
    fn the_program_argument_decides_where_to_look() {
        let root = temp("start");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let file = root.join("sub/main.hy");
        std::fs::write(&file, "").unwrap();
        let args = vec![OsString::from("--flag"), file.clone().into_os_string()];
        assert_eq!(search_start(&args), root.join("sub"));
        assert_eq!(
            search_start(&[OsString::from("--flag")]),
            PathBuf::from(".")
        );
    }
}
