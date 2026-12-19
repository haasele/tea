//! The `tea upgrade` animation: a teacup that fills while the new release is
//! fetched, verified and installed, with steam rising above it.
//!
//! stderr only, gated by [`Capabilities`] (TTY, `TERM`, `--quiet`,
//! `TEA_NO_UI`). The displayed fill eases towards the real progress every
//! frame, so the cup and the bar glide instead of jumping between phases.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::caps::Capabilities;

const FRAME: Duration = Duration::from_millis(66);
/// Lines of the block: two steam rows, the cup (4 rows), the stage line and the bar.
const HEIGHT: usize = 8;

/// Upgrade stages with the share of the bar they cover (permille).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Looking,
    Fetching,
    Verifying,
    Unpacking,
    Testing,
    Installing,
}

impl Stage {
    fn label(self) -> &'static str {
        match self {
            Stage::Looking => "Looking for fresh leaves",
            Stage::Fetching => "Pouring the new release",
            Stage::Verifying => "Checking the blend",
            Stage::Unpacking => "Letting it steep",
            Stage::Testing => "Tasting",
            Stage::Installing => "Serving",
        }
    }

    /// `(start, end)` of the stage in permille.
    fn span(self) -> (u32, u32) {
        match self {
            Stage::Looking => (0, 100),
            Stage::Fetching => (100, 700),
            Stage::Verifying => (700, 780),
            Stage::Unpacking => (780, 880),
            Stage::Testing => (880, 940),
            Stage::Installing => (940, 1000),
        }
    }
}

#[derive(Clone, Debug)]
struct State {
    stage: Stage,
    /// Progress inside the stage, 0..=1000.
    inner: u32,
    bytes: Option<(u64, Option<u64>)>,
    detail: String,
}

impl State {
    fn target(&self) -> f64 {
        let (start, end) = self.stage.span();
        f64::from(start) + f64::from(end - start) * f64::from(self.inner.min(1000)) / 1000.0
    }
}

pub(crate) struct SteepUi {
    shared: Option<Arc<Mutex<State>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SteepUi {
    /// Starts the animation when the terminal allows it; otherwise a no-op handle.
    pub(crate) fn start(caps: &Capabilities) -> SteepUi {
        let stop = Arc::new(AtomicBool::new(false));
        if !caps.animate {
            return SteepUi {
                shared: None,
                stop,
                thread: None,
            };
        }
        let shared = Arc::new(Mutex::new(State {
            stage: Stage::Looking,
            inner: 0,
            bytes: None,
            detail: String::new(),
        }));
        let handle = {
            let shared = Arc::clone(&shared);
            let stop = Arc::clone(&stop);
            let caps = caps.clone();
            thread::spawn(move || render_loop(&shared, &stop, &caps))
        };
        SteepUi {
            shared: Some(shared),
            stop,
            thread: Some(handle),
        }
    }

    pub(crate) fn stage(&self, stage: Stage, detail: &str) {
        if let Some(shared) = &self.shared {
            if let Ok(mut state) = shared.lock() {
                state.stage = stage;
                state.inner = 0;
                state.bytes = None;
                state.detail = detail.to_string();
            }
        }
    }

    /// Byte progress of the current stage (`total` when the server announced it).
    pub(crate) fn bytes(&self, done: u64, total: Option<u64>) {
        if let Some(shared) = &self.shared {
            if let Ok(mut state) = shared.lock() {
                state.bytes = Some((done, total));
                if let Some(total) = total.filter(|total| *total > 0) {
                    state.inner = (done.min(total) * 1000 / total) as u32;
                }
            }
        }
    }

    /// Stops the animation and clears its block. Idempotent.
    pub(crate) fn finish(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
        self.shared = None;
    }
}

impl Drop for SteepUi {
    fn drop(&mut self) {
        self.finish();
    }
}

fn render_loop(shared: &Mutex<State>, stop: &AtomicBool, caps: &Capabilities) {
    let mut err = io::stderr();
    let started = Instant::now();
    let mut shown = 0.0_f64;
    let mut drawn = false;
    while !stop.load(Ordering::Relaxed) {
        let state = match shared.lock() {
            Ok(state) => state.clone(),
            Err(_) => break,
        };
        // Ease towards the target; never move backwards.
        let target = state.target();
        if target > shown {
            shown += ((target - shown) * 0.18).max(1.5).min(target - shown);
        }
        let frame = (started.elapsed().as_millis() / FRAME.as_millis()) as usize;
        let lines = render_frame(&state, shown, frame, caps);
        let mut out = String::new();
        if drawn {
            out.push_str(&format!("\x1b[{HEIGHT}A"));
        }
        for line in &lines {
            out.push_str("\r\x1b[2K");
            out.push_str(line);
            out.push('\n');
        }
        if err
            .write_all(out.as_bytes())
            .and_then(|()| err.flush())
            .is_err()
        {
            return;
        }
        drawn = true;
        thread::park_timeout(FRAME);
    }
    if drawn {
        let mut out = format!("\x1b[{HEIGHT}A");
        for _ in 0..HEIGHT {
            out.push_str("\r\x1b[2K\n");
        }
        out.push_str(&format!("\x1b[{HEIGHT}A"));
        let _ = err.write_all(out.as_bytes());
        let _ = err.flush();
    }
}

fn paint(caps: &Capabilities, code: &str, text: &str) -> String {
    if caps.color {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// One frame as `HEIGHT` lines (no cursor control).
fn render_frame(state: &State, shown: f64, frame: usize, caps: &Capabilities) -> Vec<String> {
    let progress = (shown / 1000.0).clamp(0.0, 1.0);
    let (steam, wave, fill_full, fill_part, bar_full, bar_empty) = if caps.unicode {
        (
            ['\u{2219}', '\u{02da}', '\u{00b7}', ' '],
            ['~', '\u{2248}'],
            '\u{2588}',
            '\u{2593}',
            '\u{2501}',
            '\u{2500}',
        )
    } else {
        (['.', 'o', '\'', ' '], ['~', '-'], '#', '=', '=', '-')
    };

    // Steam: two columns of drifting wisps; stronger as the cup fills.
    let mut rows = Vec::new();
    for row in 0..2usize {
        let mut line = String::from("     ");
        for col in 0..6usize {
            let phase = (frame / 2 + col * 3 + row * 5) % 12;
            let visible = progress > 0.04 && phase < 6 + (progress * 6.0) as usize / 2;
            let glyph = if !visible {
                ' '
            } else {
                steam[(phase + row) % 3]
            };
            line.push(glyph);
            line.push(' ');
        }
        rows.push(paint(caps, "38;5;250", line.trim_end()));
    }

    // Cup: 2 interior rows, 8 wide. Liquid rises with progress and sways.
    let width = 8usize;
    let level = progress * 2.0;
    let mut cup = Vec::new();
    let top = if caps.unicode {
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}"
    } else {
        "+--------+"
    };
    let side = if caps.unicode { '\u{2502}' } else { '|' };
    let bottom = if caps.unicode {
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}"
    } else {
        "+--------+"
    };
    cup.push(format!("  {top}"));
    for (index, interior_row) in (0..2usize).enumerate() {
        // Row 0 is the upper one; the lower fills first.
        let fill = (level - (1 - interior_row) as f64).clamp(0.0, 1.0);
        let mut inner = String::new();
        for x in 0..width {
            let sway = ((frame + x * 2) / 3) % 2;
            if fill >= 1.0 {
                inner.push(if interior_row == 0 && level < 2.0 {
                    wave[sway]
                } else {
                    fill_full
                });
            } else if fill > 0.0 {
                inner.push(wave[sway]);
            } else {
                inner.push(' ');
            }
        }
        let handle = match index {
            0 => " \u{256d}\u{2500}\u{256e}",
            _ => " \u{2570}\u{2500}\u{256f}",
        };
        let handle = if caps.unicode {
            handle.to_string()
        } else if index == 0 {
            " .-.".to_string()
        } else {
            " '-'".to_string()
        };
        let colored: String = if caps.color {
            paint(caps, "38;5;173", &inner)
        } else {
            inner
        };
        let _ = fill_part;
        cup.push(format!(
            "  {side}{colored}{side}{}",
            paint(caps, "38;5;137", handle.trim_end())
        ));
    }
    cup.push(format!("  {bottom}"));
    for line in cup {
        rows.push(paint(caps, "38;5;137", &line).replace("\x1b[38;5;137m\x1b[", "\x1b["));
    }

    // Status: stage, bar, percentage and bytes.
    let percent = (progress * 100.0).round() as u32;
    let bar_width = caps.width.clamp(20, 60).saturating_sub(34).clamp(10, 24);
    let filled = ((progress * bar_width as f64).round() as usize).min(bar_width);
    let bar = format!(
        "{}{}",
        paint(caps, "38;5;108", &bar_full.to_string().repeat(filled)),
        paint(
            caps,
            "38;5;240",
            &bar_empty.to_string().repeat(bar_width - filled)
        ),
    );
    let bytes = match state.bytes {
        Some((done, Some(total))) => format!("  {} / {}", mib(done), mib(total)),
        Some((done, None)) => format!("  {}", mib(done)),
        None => String::new(),
    };
    let dots = ".".repeat((frame / 4) % 4);
    let label = format!("{}{:<3}", state.stage.label(), dots);
    let detail = if state.detail.is_empty() {
        String::new()
    } else {
        format!(" ({})", state.detail)
    };
    rows.push(format!(" {}{detail}", paint(caps, "1", &label)));
    rows.push(format!(" {bar} {percent:>3}%{bytes}"));
    rows.truncate(HEIGHT);
    rows
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(unicode: bool, color: bool) -> Capabilities {
        Capabilities {
            enabled: true,
            animate: true,
            color,
            unicode,
            width: 80,
        }
    }

    fn state(stage: Stage, inner: u32) -> State {
        State {
            stage,
            inner,
            bytes: None,
            detail: String::new(),
        }
    }

    #[test]
    fn target_follows_the_stage_spans() {
        assert_eq!(state(Stage::Looking, 0).target(), 0.0);
        assert_eq!(state(Stage::Fetching, 500).target(), 400.0);
        assert_eq!(state(Stage::Installing, 1000).target(), 1000.0);
        // Stage spans tile the bar without gaps.
        let order = [
            Stage::Looking,
            Stage::Fetching,
            Stage::Verifying,
            Stage::Unpacking,
            Stage::Testing,
            Stage::Installing,
        ];
        for pair in order.windows(2) {
            assert_eq!(pair[0].span().1, pair[1].span().0);
        }
    }

    #[test]
    fn frames_have_a_fixed_height_in_every_mode() {
        for (unicode, color) in [(true, true), (false, false), (true, false)] {
            for frame in 0..40 {
                for shown in [0.0, 250.0, 700.0, 1000.0] {
                    let lines = render_frame(
                        &state(Stage::Fetching, 300),
                        shown,
                        frame,
                        &caps(unicode, color),
                    );
                    assert_eq!(lines.len(), HEIGHT, "unicode={unicode} color={color}");
                }
            }
        }
    }

    #[test]
    fn plain_frames_are_ascii_and_free_of_escapes() {
        let lines = render_frame(&state(Stage::Verifying, 0), 750.0, 7, &caps(false, false));
        for line in lines {
            assert!(line.is_ascii() && !line.contains('\x1b'), "{line:?}");
        }
    }

    #[test]
    fn the_cup_fills_with_progress_and_the_bar_reports_it() {
        let empty = render_frame(&state(Stage::Looking, 0), 0.0, 3, &caps(false, false));
        let full = render_frame(
            &state(Stage::Installing, 1000),
            1000.0,
            3,
            &caps(false, false),
        );
        assert!(!empty.concat().contains('#'));
        assert!(full.concat().contains('#'));
        assert!(full.last().unwrap().contains("100%"));
        assert!(empty.last().unwrap().contains("  0%"));
    }

    #[test]
    fn byte_counters_show_in_the_status_line() {
        let mut s = state(Stage::Fetching, 500);
        s.bytes = Some((3 * 1024 * 1024, Some(6 * 1024 * 1024)));
        let lines = render_frame(&s, 400.0, 0, &caps(false, false));
        assert!(lines.last().unwrap().contains("3.0 MiB / 6.0 MiB"));
    }

    #[test]
    fn disabled_caps_start_no_thread() {
        let mut off = caps(true, true);
        off.animate = false;
        let mut ui = SteepUi::start(&off);
        assert!(ui.thread.is_none());
        ui.stage(Stage::Fetching, "x");
        ui.bytes(1, Some(2));
        ui.finish();
    }

    #[test]
    #[ignore = "prints frames for a visual check: cargo test steep_preview -- --ignored --nocapture"]
    fn steep_preview() {
        for (frame, shown) in [
            (0usize, 0.0),
            (6, 300.0),
            (12, 600.0),
            (18, 850.0),
            (24, 1000.0),
        ] {
            for line in render_frame(
                &state(Stage::Fetching, 500),
                shown,
                frame,
                &caps(true, false),
            ) {
                println!("{line}");
            }
            println!("----");
        }
    }
}
