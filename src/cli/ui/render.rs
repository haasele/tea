//! Pure rendering for the live UI. A [`Renderer`] owns a `Write` sink, so the
//! command threads use `io::stderr()` and unit tests use a `Vec<u8>` with a
//! fake clock. No clock is read here: callers pass the elapsed time in.

use std::io::{self, Write};
use std::time::Duration;

use crate::cli::help::{self, ACCENT, DIM, DIM_ACCENT, HEADING, NAME};
use crate::cli::ui::caps::Capabilities;
use crate::cli::ui::progress::Phase;
use crate::cli::ui::stats::{self, BuildReport, ProgramStats};

/// One spinner frame every 75 ms (~13.3 fps), inside the requested 12-16 fps.
pub(crate) const SPINNER_FRAME_MS: u128 = 75;

const BRAILLE: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const ASCII: [&str; 4] = ["|", "/", "-", "\\"];

/// A snapshot of the progress state at draw time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveStats {
    pub(crate) functions: u64,
    pub(crate) classes: u64,
    pub(crate) modules: u64,
    pub(crate) ir_nodes: u64,
    pub(crate) source_lines: u64,
    pub(crate) source_bytes: u64,
    pub(crate) object_bytes: u64,
    pub(crate) binary_bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameView {
    pub(crate) phase: Phase,
    /// Phase progress in permille; `None` while the phase has no measurable
    /// sub-progress (Hydro does not expose per-function lowering hooks).
    pub(crate) phase_permille: Option<u16>,
    pub(crate) overall_permille: u16,
    pub(crate) stats: LiveStats,
}

pub(crate) fn spinner(elapsed: Duration, unicode: bool) -> &'static str {
    let ticks = (elapsed.as_millis() / SPINNER_FRAME_MS) as usize;
    if unicode {
        BRAILLE[ticks % BRAILLE.len()]
    } else {
        ASCII[ticks % ASCII.len()]
    }
}

fn bar_width(width: usize) -> usize {
    if width >= 100 {
        24
    } else if width >= 72 {
        18
    } else if width >= 56 {
        12
    } else if width >= 40 {
        8
    } else {
        0
    }
}

fn full_cell(unicode: bool) -> &'static str {
    if unicode {
        "█"
    } else {
        "#"
    }
}

fn empty_cell(unicode: bool) -> &'static str {
    if unicode {
        "░"
    } else {
        "-"
    }
}

/// Filled and empty cells of a determinate bar.
fn bar(permille: u16, width: usize, unicode: bool) -> (String, String) {
    let filled = (u32::from(permille.min(1000)) * width as u32 / 1000) as usize;
    (
        full_cell(unicode).repeat(filled),
        empty_cell(unicode).repeat(width - filled),
    )
}

/// A moving lit window for phases without measurable sub-progress. No
/// percentage is fabricated; the window is purely an activity indicator.
fn pulse_bar(elapsed: Duration, width: usize, unicode: bool) -> String {
    let period = width + 6;
    let head = (elapsed.as_millis() / 55) as usize % period;
    let mut out = String::with_capacity(width);
    for cell in 0..width {
        if cell + 6 >= head && cell < head {
            out.push_str(full_cell(unicode));
        } else {
            out.push_str(empty_cell(unicode));
        }
    }
    out
}

fn percent(permille: u16) -> String {
    format!("{:>3}%", u32::from(permille.min(1000)) / 10)
}

/// The live stats tail, trimmed to the remaining line width.
fn live_stats_text(view: &FrameView, budget: usize, unicode: bool) -> String {
    let stats = &view.stats;
    let mut parts = vec![
        format!("{} fns", stats::count(stats.functions)),
        format!("{} cls", stats::count(stats.classes)),
        format!("{} mods", stats::count(stats.modules)),
        format!("{} IR", stats::count(stats.ir_nodes)),
    ];
    if stats.object_bytes > 0 {
        parts.push(format!("obj {}", stats::bytes(stats.object_bytes)));
    }
    if stats.binary_bytes > 0 {
        parts.push(format!("bin {}", stats::bytes(stats.binary_bytes)));
    }
    parts.push(format!("{} ln", stats::count(stats.source_lines)));
    parts.push(stats::bytes(stats.source_bytes));
    let separator = format!(" {} ", dot_plain(unicode));
    let mut budget = budget;
    let mut shown = Vec::new();
    for part in parts {
        let cost = part.chars().count() + separator.chars().count();
        if cost > budget {
            break;
        }
        budget -= cost;
        shown.push(part);
    }
    shown.join(&separator)
}

/// One live frame. Everything is laid out from `caps` so the exact same input
/// always produces the exact same bytes.
pub(crate) fn frame_lines(view: &FrameView, elapsed: Duration, caps: &Capabilities) -> Vec<String> {
    let width = caps.width.max(20);
    let cells = bar_width(width);
    let unicode = caps.unicode;
    let color = caps.color;
    let spinner = spinner(elapsed, unicode);
    let label = format!("{:<8}", view.phase.label());

    let pulse = view.phase_permille.is_none();
    let (phase_fill, phase_empty) = match view.phase_permille {
        Some(permille) => bar(permille, cells, unicode),
        None => (pulse_bar(elapsed, cells, unicode), String::new()),
    };
    let phase_pct = match view.phase_permille {
        Some(permille) => percent(permille),
        None => {
            if unicode {
                "···".to_string()
            } else {
                "...".to_string()
            }
        }
    };
    let (overall_fill, overall_empty) = bar(view.overall_permille, cells, unicode);
    let overall_pct = percent(view.overall_permille);

    // Plain lengths drive the layout decisions; color is applied afterwards.
    let line1_plain = if cells == 0 {
        format!("  {spinner} {label} {phase_pct}")
    } else {
        format!("  {spinner} {label} [{phase_fill}{phase_empty}] {phase_pct}")
    };
    let line2_prefix = if cells == 0 {
        format!("    overall  {overall_pct}")
    } else {
        format!("    overall  [{overall_fill}{overall_empty}] {overall_pct}")
    };
    let tail = live_stats_text(
        view,
        width.saturating_sub(line2_prefix.chars().count() + 5),
        unicode,
    );
    let line2_plain = if tail.is_empty() {
        line2_prefix.clone()
    } else {
        format!("{line2_prefix} {} {tail}", dot_plain(unicode))
    };

    if !color {
        return vec![truncate(&line1_plain, width), truncate(&line2_plain, width)];
    }

    let phase_style = if pulse { ACCENT } else { HEADING };
    let pct_style = if pulse { DIM } else { HEADING };
    let (line1, line2);
    if cells == 0 {
        line1 = format!(
            "  {} {} {}",
            help::paint(color, ACCENT, spinner),
            help::paint(color, NAME, &label),
            help::paint(color, HEADING, &phase_pct)
        );
        line2 = if tail.is_empty() {
            format!(
                "    {}  {}",
                help::paint(color, DIM, "overall"),
                help::paint(color, HEADING, &overall_pct)
            )
        } else {
            format!(
                "    {}  {} {} {}",
                help::paint(color, DIM, "overall"),
                help::paint(color, HEADING, &overall_pct),
                help::paint(color, DIM, dot_plain(unicode)),
                help::paint(color, DIM_ACCENT, &tail)
            )
        };
    } else {
        line1 = format!(
            "  {} {} [{}{}] {}",
            help::paint(color, ACCENT, spinner),
            help::paint(color, NAME, &label),
            help::paint(color, phase_style, &phase_fill),
            help::paint(color, DIM, &phase_empty),
            help::paint(color, pct_style, &phase_pct)
        );
        line2 = if tail.is_empty() {
            format!(
                "    {}  [{}{}] {}",
                help::paint(color, DIM, "overall"),
                help::paint(color, HEADING, &overall_fill),
                help::paint(color, DIM, &overall_empty),
                help::paint(color, HEADING, &overall_pct)
            )
        } else {
            format!(
                "    {}  [{}{}] {} {} {}",
                help::paint(color, DIM, "overall"),
                help::paint(color, HEADING, &overall_fill),
                help::paint(color, DIM, &overall_empty),
                help::paint(color, HEADING, &overall_pct),
                help::paint(color, DIM, dot_plain(unicode)),
                help::paint(color, DIM_ACCENT, &tail)
            )
        };
    }
    vec![line1, line2]
}

fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Writes live frames and clears them again. The renderer never prints a
/// trailing newline: the cursor rests at the end of the last line so the next
/// frame can redraw in place.
pub(crate) struct Renderer<W: Write> {
    out: W,
    caps: Capabilities,
    lines: usize,
    cursor_hidden: bool,
}

impl<W: Write> Renderer<W> {
    pub(crate) fn new(out: W, caps: Capabilities) -> Renderer<W> {
        Renderer {
            out,
            caps,
            lines: 0,
            cursor_hidden: false,
        }
    }

    pub(crate) fn draw(&mut self, view: &FrameView, elapsed: Duration) -> io::Result<()> {
        let lines = frame_lines(view, elapsed, &self.caps);
        let mut out = String::new();
        if !self.cursor_hidden {
            out.push_str("\x1b[?25l");
            self.cursor_hidden = true;
        }
        clear_block(&mut out, self.lines);
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(line);
        }
        self.lines = lines.len();
        update_signal_lines(self.lines);
        self.out.write_all(out.as_bytes())?;
        self.out.flush()
    }

    /// Remove the live block and restore the cursor. A renderer that never
    /// drew writes nothing at all (the fast-JIT path).
    pub(crate) fn clear(&mut self) -> io::Result<()> {
        if self.lines == 0 && !self.cursor_hidden {
            return Ok(());
        }
        let mut out = String::new();
        clear_block(&mut out, self.lines);
        if self.cursor_hidden {
            out.push_str("\x1b[?25h");
        }
        self.lines = 0;
        self.cursor_hidden = false;
        update_signal_lines(0);
        self.out.write_all(out.as_bytes())?;
        self.out.flush()
    }
}

fn clear_block(out: &mut String, lines: usize) {
    if lines == 0 {
        return;
    }
    out.push_str("\r\x1b[K");
    for _ in 1..lines {
        out.push_str("\x1b[1A\r\x1b[K");
    }
}

/// The renderer thread publishes its current block height for the SIGINT
/// cleanup handler; 0 means "nothing to restore".
pub(crate) static SIGNAL_LINES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn update_signal_lines(lines: usize) {
    SIGNAL_LINES.store(lines, std::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Final AOT summary
// ---------------------------------------------------------------------------

pub(crate) fn build_summary(report: &BuildReport, caps: &Capabilities) -> String {
    let color = caps.color;
    let check = if caps.unicode { "✓" } else { "+" };
    let arrow = if caps.unicode { "→" } else { "->" };
    let divider = if caps.unicode { "─" } else { "-" };
    let mut out = String::new();

    out.push_str("  ");
    out.push_str(&help::paint(color, HEADING, check));
    out.push(' ');
    out.push_str(&help::paint(color, HEADING, "Built"));
    out.push(' ');
    out.push_str(&help::paint(color, NAME, &report.name));
    out.push(' ');
    out.push_str(&help::paint(color, DIM, arrow));
    out.push(' ');
    out.push_str(&help::paint(
        color,
        ACCENT,
        &stats::display_path(&report.output),
    ));
    out.push(' ');
    out.push_str(&help::paint(color, DIM, "in"));
    out.push(' ');
    out.push_str(&stats::duration(report.total));
    out.push('\n');
    out.push_str("  ");
    out.push_str(&help::paint(
        color,
        DIM,
        &divider.repeat(caps.width.saturating_sub(2).min(64)),
    ));
    out.push('\n');

    let sources = report.sources;
    push_row(
        &mut out,
        color,
        "sources",
        &format!(
            "{} {} {} {} {}",
            plural(sources.files, "file"),
            dot_plain(caps.unicode),
            plural(sources.lines, "line"),
            dot_plain(caps.unicode),
            stats::bytes(sources.bytes)
        ),
    );
    let program = report.program;
    push_row(
        &mut out,
        color,
        "program",
        &format!(
            "{} {} {} {} {} {} {}",
            plural(program.functions, "function"),
            dot_plain(caps.unicode),
            plural(program.classes, "class"),
            dot_plain(caps.unicode),
            plural(program.modules, "module"),
            dot_plain(caps.unicode),
            plural(program.ir_nodes, "IR node")
        ),
    );
    let (timings1, timings2) = stats::timing_parts(report, dot_plain(caps.unicode));
    push_row(&mut out, color, "timings", &timings1);
    push_row(&mut out, color, "", &timings2);
    push_row(
        &mut out,
        color,
        "output",
        &format!(
            "object {} {} binary {}",
            stats::bytes(report.object_bytes),
            dot_plain(caps.unicode),
            stats::bytes(report.binary_bytes)
        ),
    );
    let runtime_tail = format!(
        " {} {} {} id {}",
        dot_plain(caps.unicode),
        stats::bytes(report.runtime_bytes),
        dot_plain(caps.unicode),
        report.runtime_id
    );
    let runtime_path = stats::elide(
        &report.runtime.display().to_string(),
        caps.width.saturating_sub(12 + runtime_tail.chars().count()),
    );
    push_row(
        &mut out,
        color,
        "runtime",
        &format!("{runtime_path}{runtime_tail}"),
    );
    let flavor = match &report.flavor {
        Some(name) => format!(
            "flavor {} ({} hot)",
            stats::elide(name, 20),
            stats::count(report.hot_functions)
        ),
        None => "flavor none".to_string(),
    };
    let pgo = if report.flavor.is_some() {
        "pgo on"
    } else {
        "pgo off"
    };
    push_row(
        &mut out,
        color,
        "profile",
        &format!(
            "opt-level speed {} {flavor} {} {pgo} {} {}",
            dot_plain(caps.unicode),
            dot_plain(caps.unicode),
            dot_plain(caps.unicode),
            report.cache.label()
        ),
    );
    let mut compiler = format!(
        "{} {} {}",
        report.compiler,
        dot_plain(caps.unicode),
        plural(report.threads as u64, "thread")
    );
    if let Some(rss) = report.peak_rss {
        compiler.push_str(&format!(
            " {} peak RSS {}",
            dot_plain(caps.unicode),
            stats::bytes(rss)
        ));
    }
    push_row(&mut out, color, "compiler", &compiler);

    out
}

fn push_row(out: &mut String, color: bool, label: &str, value: &str) {
    out.push_str("  ");
    if label.is_empty() {
        out.push_str("         ");
    } else {
        out.push_str(&help::paint(color, DIM, label));
        out.push_str(&" ".repeat(9usize.saturating_sub(label.chars().count())));
    }
    out.push(' ');
    out.push_str(value);
    out.push('\n');
}

fn dot_plain(unicode: bool) -> &'static str {
    if unicode {
        "·"
    } else {
        "|"
    }
}

fn plural(value: u64, noun: &str) -> String {
    let suffix = if value == 1 {
        ""
    } else if noun.ends_with('s') {
        "es"
    } else {
        "s"
    };
    format!("{} {noun}{suffix}", stats::count(value))
}

// ---------------------------------------------------------------------------
// JIT startup banner and optional footer
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub(crate) struct JitBanner<'a> {
    pub(crate) file: &'a str,
    pub(crate) compile: Duration,
    pub(crate) stats: ProgramStats,
    pub(crate) gc: &'a str,
    pub(crate) threads: usize,
    pub(crate) features: &'a str,
}

pub(crate) fn jit_banner(banner: &JitBanner<'_>, caps: &Capabilities) -> String {
    let color = caps.color;
    let dot = dot_plain(caps.unicode);
    let version = env!("CARGO_PKG_VERSION");
    let mut out = String::new();

    out.push_str("  ");
    out.push_str(&help::paint(color, NAME, "tea"));
    out.push(' ');
    out.push_str(&help::paint(color, DIM, version));
    out.push_str(&format!(" {dot} Hydro "));
    out.push_str(&help::paint(color, DIM, version));
    out.push_str(&format!(" {dot} Python "));
    out.push_str(&help::paint(color, DIM, hydro_ir::PYTHON_VERSION_STRING));
    out.push('\n');

    out.push_str("  ");
    out.push_str(&help::paint(color, HEADING, "engine"));
    out.push_str(" JIT ");
    out.push_str(&help::paint(color, DIM, dot));
    out.push_str(" target ");
    out.push_str(env!("TEA_TARGET"));
    out.push(' ');
    out.push_str(&help::paint(color, DIM, dot));
    out.push_str(" opt-level speed\n");

    let file = stats::elide(banner.file, caps.width.saturating_sub(46));
    out.push_str(&format!(
        "  {} {} {} compile {} {} {} {} {}",
        help::paint(color, HEADING, "file"),
        file,
        help::paint(color, DIM, dot),
        stats::duration(banner.compile),
        help::paint(color, DIM, dot),
        plural(banner.stats.functions, "function"),
        help::paint(color, DIM, dot),
        plural(banner.stats.modules, "module")
    ));
    out.push('\n');

    out.push_str("  ");
    out.push_str(&help::paint(color, HEADING, "runtime"));
    out.push_str(&format!(
        " {} {} threads {} {} ",
        banner.gc, dot, banner.threads, dot
    ));
    out.push_str(banner.features);
    out.push('\n');
    out
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct JitFooter {
    pub(crate) wall: Duration,
    pub(crate) run: Duration,
    pub(crate) peak_rss: Option<u64>,
    pub(crate) gc_collections: u64,
    pub(crate) live_objects: u64,
}

pub(crate) fn jit_footer(footer: &JitFooter, caps: &Capabilities) -> String {
    let color = caps.color;
    let dot = dot_plain(caps.unicode);
    let mut text = format!(
        "wall {} {dot} run {}",
        stats::duration(footer.wall),
        stats::duration(footer.run)
    );
    if let Some(rss) = footer.peak_rss {
        text.push_str(&format!(" {dot} peak RSS {}", stats::bytes(rss)));
    }
    if footer.gc_collections > 0 || footer.live_objects > 0 {
        text.push_str(&format!(
            " {dot} gc {} {} {dot} {} live",
            stats::count(footer.gc_collections),
            if footer.gc_collections == 1 {
                "collection"
            } else {
                "collections"
            },
            stats::count(footer.live_objects)
        ));
    }
    format!("  {} {}\n", help::paint(color, HEADING, "stats"), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ui::caps::Capabilities;

    fn caps(width: usize, unicode: bool, color: bool) -> Capabilities {
        Capabilities {
            enabled: true,
            animate: true,
            color,
            unicode,
            width,
        }
    }

    fn view() -> FrameView {
        FrameView {
            phase: Phase::Codegen,
            phase_permille: Some(500),
            overall_permille: 700,
            stats: LiveStats {
                functions: 12,
                classes: 2,
                modules: 3,
                ir_nodes: 96,
                source_lines: 43,
                source_bytes: 1024,
                object_bytes: 0,
                binary_bytes: 0,
            },
        }
    }

    #[test]
    fn spinner_runs_at_thirteen_fps() {
        let frames: Vec<&str> = (0..11)
            .map(|index| spinner(Duration::from_millis(index * SPINNER_FRAME_MS as u64), true))
            .collect();
        assert_eq!(frames[0], "⠋");
        assert_eq!(frames[1], "⠙");
        assert_eq!(frames[10], "⠋", "the cycle repeats");
        assert_eq!(spinner(Duration::from_millis(74), true), "⠋");
        assert_eq!(spinner(Duration::from_millis(75), true), "⠙");
        assert_eq!(spinner(Duration::from_millis(0), false), "|");
        assert_eq!(spinner(Duration::from_millis(75), false), "/");
    }

    #[test]
    fn plain_frame_is_exact() {
        let lines = frame_lines(&view(), Duration::from_millis(150), &caps(80, false, false));
        assert_eq!(
            lines,
            vec![
                "  - codegen  [#########---------]  50%".to_string(),
                "    overall  [############------]  70% | 12 fns | 2 cls | 3 mods | 96 IR"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn wide_frames_include_source_totals() {
        let mut view = view();
        view.overall_permille = 850;
        view.stats.source_lines = 21;
        view.stats.source_bytes = 414;
        let lines = frame_lines(&view, Duration::from_millis(150), &caps(100, false, false));
        assert!(lines[1].contains("21 ln"), "{lines:?}");
        assert!(lines[1].contains("414 B"), "{lines:?}");
        assert!(lines[1].chars().count() <= 100, "{lines:?}");
    }

    #[test]
    fn unicode_frame_uses_braille_and_blocks() {
        let lines = frame_lines(&view(), Duration::from_millis(150), &caps(80, true, false));
        assert_eq!(
            lines,
            vec![
                "  ⠹ codegen  [█████████░░░░░░░░░]  50%".to_string(),
                "    overall  [████████████░░░░░░]  70% · 12 fns · 2 cls · 3 mods · 96 IR"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn indeterminate_phase_shows_a_pulse_and_no_percentage() {
        let mut view = view();
        view.phase_permille = None;
        let lines = frame_lines(&view, Duration::from_millis(0), &caps(80, false, false));
        assert!(lines[0].contains("codegen"), "{lines:?}");
        assert!(lines[0].contains("..."), "{lines:?}");
        assert!(!lines[0].contains('%'), "{lines:?}");
    }

    #[test]
    fn narrow_terminals_drop_the_bars_then_truncate() {
        let lines = frame_lines(&view(), Duration::from_millis(150), &caps(34, false, false));
        assert!(!lines[0].contains('['), "{lines:?}");
        for line in &lines {
            assert!(line.chars().count() <= 34, "{line:?}");
        }
        let lines = frame_lines(&view(), Duration::from_millis(150), &caps(20, false, false));
        for line in &lines {
            assert!(line.chars().count() <= 20, "{line:?}");
        }
    }

    #[test]
    fn colored_frame_repaints_sgr_styles() {
        let lines = frame_lines(&view(), Duration::from_millis(150), &caps(80, true, true));
        assert!(lines[0].contains("\x1b[1;36m"), "{lines:?}");
        assert!(lines[0].contains("\x1b[1;32m"), "{lines:?}");
    }

    #[test]
    fn renderer_hides_restores_and_clears_its_block() {
        let mut out = Vec::new();
        {
            let mut renderer = Renderer::new(&mut out, caps(80, false, false));
            renderer
                .draw(&view(), Duration::from_millis(150))
                .expect("draw");
            renderer
                .draw(&view(), Duration::from_millis(225))
                .expect("redraw");
            renderer.clear().expect("clear");
        }
        let text = String::from_utf8(out).expect("utf8");
        assert!(text.starts_with("\x1b[?25l"), "{text:?}");
        assert!(text.contains("\r\x1b[K"), "{text:?}");
        assert!(text.contains("\x1b[1A\r\x1b[K"), "{text:?}");
        assert!(text.ends_with("\x1b[?25h"), "{text:?}");
        assert_eq!(SIGNAL_LINES.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    fn report() -> BuildReport {
        BuildReport {
            name: "hello".to_string(),
            output: std::path::PathBuf::from("hello"),
            sources: stats::SourceStats {
                files: 1,
                lines: 43,
                bytes: 1024,
            },
            program: ProgramStats {
                functions: 2,
                classes: 1,
                modules: 1,
                ir_nodes: 96,
            },
            object_bytes: 8 * 1024,
            binary_bytes: 2 * 1024 * 1024,
            read: Duration::from_micros(200),
            frontend: Duration::from_millis(12),
            codegen: Duration::from_millis(91),
            runtime_resolve: Duration::from_micros(100),
            link: Duration::from_millis(31),
            total: Duration::from_millis(1840),
            runtime: std::path::PathBuf::from("target/debug/libhydro_runtime.a"),
            runtime_bytes: 3 * 1024 * 1024,
            runtime_id: "1a2b3c4d".to_string(),
            compiler: "cc".to_string(),
            threads: 1,
            peak_rss: Some(142 * 1024 * 1024),
            flavor: None,
            hot_functions: 0,
            cache: stats::CacheState::Miss,
            cached: false,
        }
    }

    #[test]
    fn summary_has_the_check_line_and_tidy_rows() {
        let text = build_summary(&report(), &caps(90, false, false));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "  + Built hello -> ./hello in 1.84 s");
        assert_eq!(lines[1], format!("  {}", "-".repeat(64)));
        assert_eq!(lines[2], "  sources   1 file | 43 lines | 1.0 KiB");
        assert_eq!(
            lines[3],
            "  program   2 functions | 1 class | 1 module | 96 IR nodes"
        );
        assert!(text.contains("frontend 12.0 ms"), "{text}");
        assert!(text.contains("link 31.0 ms"), "{text}");
        assert!(text.contains("object 8.0 KiB | binary 2.0 MiB"), "{text}");
        assert!(text.contains("id 1a2b3c4d"), "{text}");
        assert!(text.contains("cache miss"), "{text}");
        assert!(text.contains("peak RSS 142 MiB"), "{text}");
    }

    #[test]
    fn unicode_summary_uses_the_success_glyph_and_arrows() {
        let text = build_summary(&report(), &caps(90, true, false));
        assert!(
            text.starts_with("  ✓ Built hello → ./hello in 1.84 s"),
            "{text}"
        );
        assert!(text.contains('─'), "{text}");
    }

    #[test]
    fn banner_reports_the_required_jit_facts() {
        let banner = JitBanner {
            file: "hello.py",
            compile: Duration::from_micros(830),
            stats: ProgramStats {
                functions: 2,
                classes: 1,
                modules: 1,
                ir_nodes: 96,
            },
            gc: "gc mixed roots (adaptive)",
            threads: 1,
            features: "JIT, precise roots, profile off",
        };
        let text = jit_banner(&banner, &caps(100, false, false));
        for needle in [
            "tea ",
            "Hydro ",
            "Python 3.14.9",
            "engine JIT",
            "target ",
            "opt-level speed",
            "compile 830 us",
            "2 functions",
            "1 module",
            "gc mixed roots (adaptive)",
            "threads 1",
            "precise roots",
        ] {
            assert!(text.contains(needle), "missing '{needle}' in:\n{text}");
        }
    }

    #[test]
    fn footer_adds_stats_only_when_asked() {
        let footer = JitFooter {
            wall: Duration::from_millis(2),
            run: Duration::from_millis(1),
            peak_rss: Some(18 * 1024 * 1024),
            gc_collections: 3,
            live_objects: 128,
        };
        let text = jit_footer(&footer, &caps(100, false, false));
        assert!(text.contains("wall 2.0 ms"), "{text}");
        assert!(text.contains("run 1.0 ms"), "{text}");
        assert!(text.contains("gc 3 collections"), "{text}");
        assert!(text.contains("128 live"), "{text}");
    }

    #[test]
    fn a_renderer_that_never_drew_writes_nothing() {
        let mut out = Vec::new();
        let mut renderer = Renderer::new(&mut out, caps(80, false, false));
        renderer.clear().expect("clear");
        assert!(out.is_empty());
    }
}
