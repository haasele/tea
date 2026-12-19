//! Zed extension for tea and Hydro Semantics.
//!
//! Two language servers run for `.hy` files:
//!
//! * `tea` (`tea lsp`): diagnostics from `tea check --json` (including the
//!   Hydro Semantics `HYD04xx` rules for projects whose `hydro.toml` sets
//!   `semantics = "hydro"`), composable completion after `run` and
//!   `hydro.toml` completion. It also runs for Python and TOML files.
//! * `hydro-pyright`: Pyright with the `python` language id, which gives
//!   `.hy` files completion, hover and go-to-definition for the standard
//!   library and installed third-party packages (`docker.`, `numpy.`, ...).
//!   A `basedpyright-langserver` or `pyright-langserver` on `PATH` is used
//!   when present; otherwise Pyright is installed through npm.

use zed_extension_api::{self as zed, LanguageServerId, Result};

const PYRIGHT_PACKAGE: &str = "pyright";
const PYRIGHT_ENTRY: &str = "node_modules/pyright/langserver.index.js";

struct TeaExtension {
    pyright_installed: bool,
}

impl TeaExtension {
    fn tea_command(worktree: &zed::Worktree) -> Result<zed::Command> {
        let command = worktree.which("tea").ok_or_else(|| {
            "tea was not found on PATH; install it from https://github.com/haasele/tea".to_string()
        })?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".to_string()],
            env: worktree.shell_env(),
        })
    }

    fn pyright_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        for binary in ["basedpyright-langserver", "pyright-langserver"] {
            if let Some(command) = worktree.which(binary) {
                return Ok(zed::Command {
                    command,
                    args: vec!["--stdio".to_string()],
                    env: worktree.shell_env(),
                });
            }
        }
        if !self.pyright_installed {
            zed::set_language_server_installation_status(
                id,
                &zed::LanguageServerInstallationStatus::CheckingForUpdate,
            );
            let installed = zed::npm_package_installed_version(PYRIGHT_PACKAGE)?;
            if installed.is_none() {
                zed::set_language_server_installation_status(
                    id,
                    &zed::LanguageServerInstallationStatus::Downloading,
                );
                let latest = zed::npm_package_latest_version(PYRIGHT_PACKAGE)?;
                zed::npm_install_package(PYRIGHT_PACKAGE, &latest)?;
            }
            zed::set_language_server_installation_status(
                id,
                &zed::LanguageServerInstallationStatus::None,
            );
            self.pyright_installed = true;
        }
        let entry = std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(PYRIGHT_ENTRY);
        Ok(zed::Command {
            command: zed::node_binary_path()?,
            args: vec![
                entry.to_string_lossy().into_owned(),
                "--stdio".to_string(),
            ],
            env: worktree.shell_env(),
        })
    }
}

impl zed::Extension for TeaExtension {
    fn new() -> Self {
        TeaExtension {
            pyright_installed: false,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        match language_server_id.as_ref() {
            "hydro-pyright" => self.pyright_command(language_server_id, worktree),
            _ => Self::tea_command(worktree),
        }
    }
}

zed::register_extension!(TeaExtension);
