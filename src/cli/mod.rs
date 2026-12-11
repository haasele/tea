//! Command-line handling for the `tea` binary.
//!
//! Layout:
//! - [`args`] parses the flags shared by the subcommands,
//! - [`dispatch`] maps the first positional argument to a command,
//! - [`commands`] holds one module per subcommand,
//! - [`diag`] renders frontend diagnostics,
//! - [`help`] renders the overview, command pages and the complete reference.

pub(crate) mod args;
pub(crate) mod commands;
pub(crate) mod diag;
pub(crate) mod dispatch;
pub(crate) mod help;
pub(crate) mod ui;

use std::process::ExitCode;

use diag::ColorMode;

/// A failure that terminates the CLI.
///
/// `message` is `None` when the command already printed its output (for
/// example a list of frontend diagnostics or the C compiler's stderr).
/// `usage` requests the overview appended below the message.
#[derive(Debug)]
pub(crate) struct CliError {
    pub(crate) code: u8,
    pub(crate) message: Option<String>,
    usage: bool,
}

impl CliError {
    pub(crate) fn new(code: u8, message: impl Into<String>) -> CliError {
        CliError {
            code,
            message: Some(message.into()),
            usage: false,
        }
    }

    pub(crate) fn silent(code: u8) -> CliError {
        CliError {
            code,
            message: None,
            usage: false,
        }
    }

    pub(crate) fn usage(message: impl Into<String>) -> CliError {
        CliError {
            code: 2,
            message: Some(message.into()),
            usage: true,
        }
    }

    /// The overview for an invocation without a command: exit status 2 on
    /// stderr, with no extra "missing command" line.
    pub(crate) fn no_command(color: ColorMode) -> CliError {
        let overview = help::render_overview(color.use_color_on_stderr(), help::terminal_width());
        CliError {
            code: 2,
            message: Some(overview.trim_end().to_string()),
            usage: false,
        }
    }

    /// Append the overview to a usage error, styled for stderr.
    pub(crate) fn with_usage(mut self, color: ColorMode) -> CliError {
        if self.usage {
            if let Some(message) = self.message.take() {
                let overview =
                    help::render_overview(color.use_color_on_stderr(), help::terminal_width());
                self.message = Some(format!("{}\n\n{}", message, overview.trim_end()));
            }
        }
        self
    }
}

pub(crate) type CliResult = Result<ExitCode, CliError>;
