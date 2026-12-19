//! Live terminal feedback for the AOT and JIT pipelines.
//!
//! Layout:
//! - [`caps`] decides whether the UI may draw at all (stderr TTY, TERM,
//!   `TEA_NO_UI`, `--quiet`, locale, colour rules),
//! - [`progress`] is the lock-free handle passed into the build/infuse
//!   pipelines plus the renderer thread,
//! - [`render`] holds the pure frame/summary/banner renderers, so unit tests
//!   can feed a `Write` sink and fake elapsed time,
//! - [`stats`] derives the nerdy counters from the public IR and the
//!   filesystem.
//!
//! Nothing in here writes to stdout: all UI is stderr-only.

pub(crate) mod caps;
pub(crate) mod progress;
pub(crate) mod render;
pub(crate) mod steep;
pub(crate) mod stats;

use std::env;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cli::args::Verbosity;
use crate::cli::diag::ColorMode;

use caps::Capabilities;
use progress::Progress;
use render::{JitBanner, JitFooter};
use stats::BuildReport;

/// Delay before the first animated frame. Short compiles finish first and
/// never draw; long ones still feel immediate.
pub(crate) const BUILD_SPINNER_DELAY: std::time::Duration = std::time::Duration::from_millis(25);
pub(crate) const JIT_SPINNER_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

/// Set when `--no-ui` appeared before the command name.
static GLOBAL_NO_UI: AtomicBool = AtomicBool::new(false);

pub(crate) fn request_no_ui() {
    GLOBAL_NO_UI.store(true, Ordering::Relaxed);
}

fn no_ui_requested() -> bool {
    GLOBAL_NO_UI.load(Ordering::Relaxed)
}

/// The UI context for one command invocation.
#[derive(Clone, Debug)]
pub(crate) struct Ui {
    caps: Capabilities,
}

impl Ui {
    pub(crate) fn detect(mode: ColorMode, verbosity: Verbosity, no_ui: bool) -> Ui {
        Ui {
            caps: Capabilities::detect(mode, verbosity, no_ui || no_ui_requested()),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.caps.enabled
    }

    pub(crate) fn progress(&self, delay: std::time::Duration) -> Progress {
        Progress::new(&self.caps, delay)
    }

    pub(crate) fn print_banner(&self, banner: &JitBanner<'_>) {
        if self.caps.enabled {
            eprint!("{}", render::jit_banner(banner, &self.caps));
        }
    }

    pub(crate) fn print_footer(&self, footer: &JitFooter) {
        if self.caps.enabled {
            eprint!("{}", render::jit_footer(footer, &self.caps));
        }
    }

    /// Rich summary on a terminal; a plain one-liner everywhere else. `quiet`
    /// suppresses even that.
    pub(crate) fn finish_build(&self, report: &BuildReport, quiet: bool) {
        if self.caps.enabled {
            eprint!("{}", render::build_summary(report, &self.caps));
        } else if !quiet {
            eprintln!("{}", stats::one_line(report));
        }
    }
}

/// GC configuration as the runtime will see it, in the banner's wording.
pub(crate) fn gc_description() -> String {
    let env_value = |name: &str| env::var(name).ok();
    let stress = env_value("HYDRO_GC_STRESS").is_some_and(|value| value.trim() == "1");
    let mode = if stress {
        "gc stress"
    } else {
        match env_value("HYDRO_GC_PRECISE").as_deref().map(str::trim) {
            Some("1") => "gc strict precise",
            Some("0") => "gc conservative scan",
            _ => "gc mixed roots",
        }
    };
    let pinned = env_value("HYDRO_GC_THRESHOLD")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .is_some();
    let adaptive = !pinned
        && env_value("HYDRO_GC_ADAPTIVE").is_none_or(|value| value.trim() != "0")
        && !stress;
    format!("{mode} ({})", if adaptive { "adaptive" } else { "fixed" })
}

/// Runtime feature line for the JIT banner.
pub(crate) fn runtime_features() -> String {
    let precise = env::var("HYDRO_GC_PRECISE")
        .map(|value| value.trim() != "0")
        .unwrap_or(true);
    let roots = if precise {
        "precise roots"
    } else {
        "conservative roots"
    };
    format!("JIT, {roots}, profile off")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_is_disabled_without_a_terminal() {
        // The test harness redirects stderr, so real detection must stay quiet.
        let ui = Ui::detect(ColorMode::Auto, Verbosity::Normal, false);
        assert!(!ui.enabled());
    }
}
