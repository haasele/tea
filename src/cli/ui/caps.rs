//! Terminal capability detection for the live UI.
//!
//! Everything here is stderr-centric: the UI never writes to stdout, so the
//! decisions are made once for stderr. Detection itself is a handful of cheap
//! environment lookups and one `isatty`, because a sub-50 ms `tea infuse` must
//! not pay for a terminal library it never uses.

use std::env;
use std::io::IsTerminal;

use crate::cli::args::Verbosity;
use crate::cli::diag::ColorMode;
use crate::cli::help;

/// What the renderer may use on the current stderr.
#[derive(Clone, Debug)]
pub(crate) struct Capabilities {
    /// The rich UI (animation, banner, summary box) is allowed.
    pub(crate) enabled: bool,
    /// Animation is allowed (rich UI without `--verbose` log interleaving).
    pub(crate) animate: bool,
    pub(crate) color: bool,
    /// Braille spinner and Unicode separators; false selects ASCII frames.
    pub(crate) unicode: bool,
    pub(crate) width: usize,
}

impl Capabilities {
    /// Detect for the real process environment and stderr.
    pub(crate) fn detect(mode: ColorMode, verbosity: Verbosity, no_ui: bool) -> Capabilities {
        let terminal = std::io::stderr().is_terminal();
        let lookup = |name: &str| env::var_os(name).and_then(|value| value.into_string().ok());
        let width = if terminal { help::terminal_width() } else { 80 };
        Capabilities::detect_with(terminal, width, mode, verbosity, no_ui, &lookup)
    }

    /// Pure detection, so tests can feed a fake environment.
    pub(crate) fn detect_with(
        terminal: bool,
        width: usize,
        mode: ColorMode,
        verbosity: Verbosity,
        no_ui: bool,
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Capabilities {
        let no_ui = no_ui || get("TEA_NO_UI").is_some_and(|value| truthy(&value));
        let enabled = terminal
            && !no_ui
            && !verbosity.is_quiet()
            && !get("TERM").is_some_and(|value| value.trim().eq_ignore_ascii_case("dumb"));
        Capabilities {
            enabled,
            animate: enabled && !verbosity.is_verbose(),
            color: enabled && mode.use_color_on(terminal),
            unicode: locale_is_utf8(get),
            width: width.max(20),
        }
    }
}

/// `TEA_NO_UI`-style switch: set and not explicitly off.
fn truthy(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
}

/// Whether the active locale promises UTF-8, in `LC_ALL`/`LC_CTYPE`/`LANG`
/// precedence order. An unset locale is treated as non-UTF-8 so we stay safe
/// on minimal `C` setups.
fn locale_is_utf8(get: &dyn Fn(&str) -> Option<String>) -> bool {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|name| get(name))
        .find(|value| !value.trim().is_empty());
    let Some(locale) = locale else {
        return false;
    };
    let normalized = locale.to_ascii_lowercase().replace(['-', '_'], "");
    normalized.contains("utf8")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: Vec<(&'static str, &'static str)>) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn non_tty_and_quiet_disable_the_ui() {
        let get = env_of(vec![]);
        let caps =
            Capabilities::detect_with(false, 80, ColorMode::Auto, Verbosity::Normal, false, &get);
        assert!(!caps.enabled);
        assert!(!caps.animate);

        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Auto, Verbosity::Quiet, false, &get);
        assert!(!caps.enabled);
    }

    #[test]
    fn no_ui_switches_disable_the_ui() {
        let get = env_of(vec![("TEA_NO_UI", "1")]);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Auto, Verbosity::Normal, false, &get);
        assert!(!caps.enabled);

        let get = env_of(vec![("TERM", "dumb")]);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Auto, Verbosity::Normal, false, &get);
        assert!(!caps.enabled);

        let get = env_of(vec![]);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Auto, Verbosity::Normal, true, &get);
        assert!(!caps.enabled);
    }

    #[test]
    fn verbose_withholds_animation_but_keeps_the_summary() {
        let get = env_of(vec![]);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Auto, Verbosity::Verbose, false, &get);
        assert!(caps.enabled);
        assert!(!caps.animate);
    }

    #[test]
    fn utf8_locale_enables_unicode_frames() {
        for locale in ["en_US.UTF-8", "C.utf8", "de_DE.utf-8"] {
            let get = env_of(vec![("LANG", locale)]);
            assert!(locale_is_utf8(&get), "{locale}");
        }
        for locale in ["C", "POSIX", "en_US.ISO-8859-1"] {
            let get = env_of(vec![("LANG", locale)]);
            assert!(!locale_is_utf8(&get), "{locale}");
        }
        let get = env_of(vec![]);
        assert!(!locale_is_utf8(&get));
        let get = env_of(vec![("LC_ALL", "C"), ("LANG", "en_US.UTF-8")]);
        assert!(!locale_is_utf8(&get), "LC_ALL must win");
    }

    #[test]
    fn color_follows_the_requested_mode() {
        let get = env_of(vec![]);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Always, Verbosity::Normal, false, &get);
        assert!(caps.color);
        let caps =
            Capabilities::detect_with(true, 80, ColorMode::Never, Verbosity::Normal, false, &get);
        assert!(!caps.color);
    }
}
