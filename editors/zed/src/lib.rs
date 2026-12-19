//! Zed extension for tea and Hydro Semantics.
//!
//! The language server is `tea lsp` (diagnostics from `tea check --json`,
//! including the Hydro Semantics `HYD04xx` rules for projects whose
//! `hydro.toml` sets `semantics = "hydro"`). Zed starts it for `.hy` files and
//! for Python files.

use zed_extension_api::{self as zed, LanguageServerId, Result};

struct TeaExtension;

impl zed::Extension for TeaExtension {
    fn new() -> Self {
        TeaExtension
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let command = worktree.which("tea").ok_or_else(|| {
            "tea was not found on PATH; install it from https://github.com/haasele/tea".to_string()
        })?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".to_string()],
            env: worktree.shell_env(),
        })
    }
}

zed::register_extension!(TeaExtension);
