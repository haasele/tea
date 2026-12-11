//! The shared progress handle passed into the build/JIT pipelines.
//!
//! The worker only performs atomic stores; a separate renderer thread reads
//! them and writes complete frames to stderr. Nothing on the compiler hot path
//! takes a lock or allocates. A renderer that would finish before its start
//! delay draws nothing at all, so sub-50 ms `tea infuse` runs stay quiet.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::cli::ui::caps::Capabilities;
use crate::cli::ui::render::{self, FrameView, LiveStats, Renderer, SPINNER_FRAME_MS};
use crate::cli::ui::stats::ProgramStats;

/// Animation cadence; four ticks per spinner frame.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Sentinel for "this phase has no measurable sub-progress".
const INDETERMINATE: u32 = u32::MAX;

/// The AOT pipeline phases, in execution order. Weights sum to 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Read,
    Frontend,
    Codegen,
    Runtime,
    Link,
}

impl Phase {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Phase::Read => "read",
            Phase::Frontend => "frontend",
            Phase::Codegen => "codegen",
            Phase::Runtime => "runtime",
            Phase::Link => "link",
        }
    }

    /// Phase weight in permille; all weights sum to 1000.
    fn weight(self) -> u32 {
        match self {
            Phase::Read => 20,
            Phase::Frontend => 330,
            Phase::Codegen => 450,
            Phase::Runtime => 50,
            Phase::Link => 150,
        }
    }

    /// Overall progress (permille) when the phase starts.
    fn start(self) -> u32 {
        match self {
            Phase::Read => 0,
            Phase::Frontend => 20,
            Phase::Codegen => 350,
            Phase::Runtime => 800,
            Phase::Link => 850,
        }
    }
}

struct Shared {
    phase: AtomicUsize,
    phase_permille: AtomicU32,
    overall_permille: AtomicU32,
    functions: AtomicU64,
    classes: AtomicU64,
    modules: AtomicU64,
    ir_nodes: AtomicU64,
    source_lines: AtomicU64,
    source_bytes: AtomicU64,
    object_bytes: AtomicU64,
    binary_bytes: AtomicU64,
    version: AtomicU64,
    done: AtomicBool,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            phase: AtomicUsize::new(Phase::Read as usize),
            phase_permille: AtomicU32::new(INDETERMINATE),
            overall_permille: AtomicU32::new(0),
            functions: AtomicU64::new(0),
            classes: AtomicU64::new(0),
            modules: AtomicU64::new(0),
            ir_nodes: AtomicU64::new(0),
            source_lines: AtomicU64::new(0),
            source_bytes: AtomicU64::new(0),
            object_bytes: AtomicU64::new(0),
            binary_bytes: AtomicU64::new(0),
            version: AtomicU64::new(0),
            done: AtomicBool::new(false),
        }
    }

    fn bump(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    fn view(&self) -> FrameView {
        let phase = match self.phase.load(Ordering::Relaxed) {
            1 => Phase::Frontend,
            2 => Phase::Codegen,
            3 => Phase::Runtime,
            4 => Phase::Link,
            _ => Phase::Read,
        };
        let raw = self.phase_permille.load(Ordering::Relaxed);
        FrameView {
            phase,
            phase_permille: if raw == INDETERMINATE {
                None
            } else {
                Some(raw.min(1000) as u16)
            },
            overall_permille: self.overall_permille.load(Ordering::Relaxed).min(1000) as u16,
            stats: LiveStats {
                functions: self.functions.load(Ordering::Relaxed),
                classes: self.classes.load(Ordering::Relaxed),
                modules: self.modules.load(Ordering::Relaxed),
                ir_nodes: self.ir_nodes.load(Ordering::Relaxed),
                source_lines: self.source_lines.load(Ordering::Relaxed),
                source_bytes: self.source_bytes.load(Ordering::Relaxed),
                object_bytes: self.object_bytes.load(Ordering::Relaxed),
                binary_bytes: self.binary_bytes.load(Ordering::Relaxed),
            },
        }
    }

    fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

/// A progress handle. Constructed even when the UI is disabled so callers can
/// instrument unconditionally; every method is then a no-op.
pub(crate) struct Progress {
    shared: Arc<Shared>,
    renderer: Option<RendererThread>,
}

struct RendererThread {
    handle: JoinHandle<()>,
}

impl Progress {
    pub(crate) fn new(caps: &Capabilities, delay: Duration) -> Progress {
        let shared = Arc::new(Shared::new());
        let renderer = if caps.animate {
            let shared = Arc::clone(&shared);
            let caps = caps.clone();
            thread::Builder::new()
                .name("tea-ui".to_string())
                .spawn(move || render_loop(shared, caps, delay))
                .ok()
                .map(|handle| RendererThread { handle })
        } else {
            None
        };
        Progress { shared, renderer }
    }

    pub(crate) fn begin(&self, phase: Phase) {
        self.shared.phase.store(phase as usize, Ordering::Relaxed);
        self.shared
            .phase_permille
            .store(INDETERMINATE, Ordering::Relaxed);
        self.shared
            .overall_permille
            .store(phase.start(), Ordering::Relaxed);
        self.shared.bump();
    }

    pub(crate) fn phase_progress(&self, permille: u16) {
        let permille = u32::from(permille.min(1000));
        let phase = self.current_phase();
        self.shared
            .phase_permille
            .store(permille, Ordering::Relaxed);
        let overall = phase.start() + phase.weight() * permille / 1000;
        self.shared
            .overall_permille
            .store(overall, Ordering::Relaxed);
        self.shared.bump();
    }

    pub(crate) fn complete(&self, phase: Phase) {
        self.shared.phase.store(phase as usize, Ordering::Relaxed);
        self.phase_progress(1000);
    }

    pub(crate) fn set_program_stats(&self, stats: &ProgramStats) {
        self.shared
            .functions
            .store(stats.functions, Ordering::Relaxed);
        self.shared.classes.store(stats.classes, Ordering::Relaxed);
        self.shared.modules.store(stats.modules, Ordering::Relaxed);
        self.shared
            .ir_nodes
            .store(stats.ir_nodes, Ordering::Relaxed);
        self.shared.bump();
    }

    pub(crate) fn set_source_stats(&self, lines: u64, bytes: u64) {
        self.shared.source_lines.store(lines, Ordering::Relaxed);
        self.shared.source_bytes.store(bytes, Ordering::Relaxed);
        self.shared.bump();
    }

    pub(crate) fn set_object_bytes(&self, bytes: u64) {
        self.shared.object_bytes.store(bytes, Ordering::Relaxed);
        self.shared.bump();
    }

    pub(crate) fn set_binary_bytes(&self, bytes: u64) {
        self.shared.binary_bytes.store(bytes, Ordering::Relaxed);
        self.shared.bump();
    }

    fn current_phase(&self) -> Phase {
        match self.shared.phase.load(Ordering::Relaxed) {
            1 => Phase::Frontend,
            2 => Phase::Codegen,
            3 => Phase::Runtime,
            4 => Phase::Link,
            _ => Phase::Read,
        }
    }

    /// Stop the renderer, wait for it (it is parked, so this is immediate) and
    /// clear the frame. Safe to call more than once.
    pub(crate) fn finish(&mut self) {
        let Some(renderer) = self.renderer.take() else {
            return;
        };
        self.shared.done.store(true, Ordering::Relaxed);
        renderer.handle.thread().unpark();
        let _ = renderer.handle.join();
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.finish();
    }
}

fn render_loop(shared: Arc<Shared>, caps: Capabilities, delay: Duration) {
    let _signals = SignalGuard::install();
    let started = Instant::now();
    let first_frame = started + delay;
    let mut renderer = Renderer::new(io::stderr(), caps);
    let mut last_frame = u64::MAX;
    let mut last_version = u64::MAX;

    loop {
        if shared.finished() {
            break;
        }
        let now = Instant::now();
        if now < first_frame {
            thread::park_timeout(first_frame - now);
            continue;
        }
        let elapsed = now.duration_since(started);
        let frame = (elapsed.as_millis() / SPINNER_FRAME_MS) as u64;
        let version = shared.version.load(Ordering::Relaxed);
        if frame == last_frame && version == last_version {
            thread::park_timeout(FRAME_INTERVAL);
            continue;
        }
        let view = shared.view();
        if renderer.draw(&view, elapsed).is_err() {
            break;
        }
        last_frame = frame;
        last_version = version;
        if shared.finished() {
            break;
        }
        thread::park_timeout(FRAME_INTERVAL);
    }
    let _ = renderer.clear();
}

// ---------------------------------------------------------------------------
// Cursor cleanup on SIGINT / SIGTERM
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod signals {
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Whether a live block may currently be on screen. Set by the guard.
    static ACTIVE: AtomicBool = AtomicBool::new(false);

    pub(super) struct SignalGuard {
        int: libc::sigaction,
        term: libc::sigaction,
        installed_int: bool,
        installed_term: bool,
    }

    impl SignalGuard {
        pub(super) fn install() -> SignalGuard {
            ACTIVE.store(true, Ordering::SeqCst);
            let mut guard = SignalGuard {
                // SAFETY: a zeroed sigaction is a valid scratch value; both
                // fields are only used when the matching install succeeded.
                int: unsafe { std::mem::zeroed() },
                term: unsafe { std::mem::zeroed() },
                installed_int: false,
                installed_term: false,
            };
            // SAFETY: the handler only performs async-signal-safe calls
            // (write, sigaction, raise) and reads atomic flags.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = restore_terminal as *const () as libc::sighandler_t;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                if libc::sigaction(libc::SIGINT, &action, &mut guard.int) == 0 {
                    guard.installed_int = true;
                }
                if libc::sigaction(libc::SIGTERM, &action, &mut guard.term) == 0 {
                    guard.installed_term = true;
                }
                if !guard.installed_int || !guard.installed_term {
                    ACTIVE.store(false, Ordering::SeqCst);
                    if guard.installed_int {
                        libc::sigaction(libc::SIGINT, &guard.int, std::ptr::null_mut());
                        guard.installed_int = false;
                    }
                    if guard.installed_term {
                        libc::sigaction(libc::SIGTERM, &guard.term, std::ptr::null_mut());
                        guard.installed_term = false;
                    }
                }
            }
            guard
        }
    }

    impl Drop for SignalGuard {
        fn drop(&mut self) {
            ACTIVE.store(false, Ordering::SeqCst);
            // SAFETY: restoring saved dispositions from the installing thread;
            // each entry was written by a successful sigaction call.
            unsafe {
                if self.installed_int {
                    libc::sigaction(libc::SIGINT, &self.int, std::ptr::null_mut());
                }
                if self.installed_term {
                    libc::sigaction(libc::SIGTERM, &self.term, std::ptr::null_mut());
                }
            }
        }
    }

    extern "C" fn restore_terminal(signal: libc::c_int) {
        if ACTIVE.load(Ordering::Relaxed) {
            let lines = super::render::SIGNAL_LINES.load(Ordering::Relaxed);
            let mut buffer = [0u8; 96];
            let mut len = 0;
            push(&mut buffer, &mut len, b"\r\x1b[K");
            for _ in 1..lines {
                push(&mut buffer, &mut len, b"\x1b[1A\r\x1b[K");
            }
            push(&mut buffer, &mut len, b"\x1b[?25h");
            // SAFETY: writing this process' fixed cleanup sequence to fd 2.
            unsafe {
                libc::write(2, buffer.as_ptr() as *const libc::c_void, len);
            }
        }
        // SAFETY: reset the default disposition and re-deliver the signal so
        // the exit status and core-dump behaviour match an unhandled signal.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }

    fn push(buffer: &mut [u8; 96], len: &mut usize, text: &[u8]) {
        let end = (*len + text.len()).min(buffer.len());
        if *len < end {
            buffer[*len..end].copy_from_slice(&text[..end - *len]);
            *len = end;
        }
    }
}

#[cfg(unix)]
use signals::SignalGuard;

#[cfg(not(unix))]
struct SignalGuard;

#[cfg(not(unix))]
impl SignalGuard {
    fn install() -> SignalGuard {
        SignalGuard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(animate: bool) -> Capabilities {
        Capabilities {
            enabled: true,
            animate,
            color: false,
            unicode: false,
            width: 80,
        }
    }

    #[test]
    fn phases_cover_the_whole_bar() {
        assert_eq!(Phase::Read.start(), 0);
        assert_eq!(Phase::Link.start() + Phase::Link.weight(), 1000);
        assert_eq!(
            Phase::Frontend.start(),
            Phase::Read.start() + Phase::Read.weight()
        );
        assert_eq!(
            Phase::Codegen.start(),
            Phase::Frontend.start() + Phase::Frontend.weight()
        );
        assert_eq!(
            Phase::Runtime.start(),
            Phase::Codegen.start() + Phase::Codegen.weight()
        );
        assert_eq!(
            Phase::Link.start(),
            Phase::Runtime.start() + Phase::Runtime.weight()
        );
    }

    #[test]
    fn overall_progress_is_weighted() {
        let mut progress = Progress::new(&caps(false), Duration::ZERO);
        progress.begin(Phase::Codegen);
        assert_eq!(
            progress.shared.overall_permille.load(Ordering::Relaxed),
            350
        );
        progress.phase_progress(500);
        assert_eq!(
            progress.shared.overall_permille.load(Ordering::Relaxed),
            575
        );
        progress.complete(Phase::Codegen);
        assert_eq!(
            progress.shared.overall_permille.load(Ordering::Relaxed),
            800
        );
        progress.finish();
    }

    #[test]
    fn disabled_progress_spawns_no_renderer_and_stays_silent() {
        let mut progress = Progress::new(&caps(false), Duration::ZERO);
        progress.begin(Phase::Read);
        progress.set_program_stats(&ProgramStats {
            functions: 2,
            classes: 1,
            modules: 1,
            ir_nodes: 9,
        });
        progress.finish();
        assert!(progress.renderer.is_none());
    }
}
