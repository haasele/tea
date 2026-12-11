//! `tea build` / `tea brew`: AOT-compile a program, link it and mark it
//! executable. `brew` is the flavor-oriented name and also accepts `--flavor`.

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::embedded_runtime::{self, RUNTIME_LIB_NAME};
use super::{read_source, unwrap_or_report};
use crate::cli::args::{parse_build, Verbosity};
use crate::cli::ui::progress::Phase;
use crate::cli::ui::stats::{self, BuildReport, CacheState, ProgramStats, SourceStats};
use crate::cli::ui::{self, Ui};
use crate::cli::{CliError, CliResult};
use crate::profile;

/// Build cache location, relative to the working directory.
const CACHE_DIR: &str = ".tea/cache";

pub(crate) fn cmd_build(args: &[OsString], verbosity: Verbosity) -> CliResult {
    build(args, verbosity, "build")
}

/// `tea brew`: the AOT build under its flavor-oriented name.
pub(crate) fn cmd_brew(args: &[OsString], verbosity: Verbosity) -> CliResult {
    build(args, verbosity, "brew")
}

fn build(args: &[OsString], verbosity: Verbosity, command: &str) -> CliResult {
    let options = parse_build(args, command, verbosity)?;
    let verbose = options.diagnostics.verbosity.is_verbose();
    // `--json` is a machine-readable diagnostics mode: keep success output out
    // of stderr so a consumer never has to strip a status line.
    let quiet = options.diagnostics.verbosity.is_quiet() || options.diagnostics.json;
    let ui = Ui::detect(
        options.diagnostics.color,
        options.diagnostics.verbosity,
        options.diagnostics.no_ui || options.diagnostics.json,
    );
    let mut progress = ui.progress(ui::BUILD_SPINNER_DELAY);
    let started = Instant::now();

    // Loading the flavor before doing any work makes a typo fail fast.
    let flavor = match options.flavor.as_deref() {
        Some(name) => Some(profile::load(name)?),
        None => None,
    };

    progress.begin(Phase::Read);
    let read_start = Instant::now();
    let source = read_source(&options.file)?;
    let read = read_start.elapsed();
    progress.complete(Phase::Read);

    progress.begin(Phase::Frontend);
    let frontend_start = Instant::now();
    let program_result = hydro_frontend::check_file(&options.file);
    let frontend = frontend_start.elapsed();
    if program_result.is_err() {
        // Render diagnostics on a clean line, exactly as before this UI.
        progress.finish();
    }
    let program = unwrap_or_report(
        program_result,
        &source,
        &options.file,
        "compile",
        &options.diagnostics,
    )?;
    progress.complete(Phase::Frontend);
    let mut program_stats = ProgramStats::default();
    let mut sources = SourceStats::default();
    if ui.enabled() {
        program_stats = ProgramStats::compute(&program);
        sources = stats::source_stats(&options.file, &source, &program);
        progress.set_program_stats(&program_stats);
        progress.set_source_stats(sources.lines, sources.bytes);
    }
    if verbose {
        eprintln!("tea: {command}: frontend {:.1} ms", millis(frontend));
        if let Some(flavor) = &flavor {
            eprintln!(
                "tea: {command}: flavor '{}' ({} hot functions)",
                flavor.name,
                flavor.function_count()
            );
        }
    }

    let output = options
        .output
        .unwrap_or_else(|| default_output(&options.file));
    progress.begin(Phase::Runtime);
    let runtime_start = Instant::now();
    let runtime = resolve_runtime_lib(options.runtime_lib.as_deref())?;
    let runtime_resolve = runtime_start.elapsed();
    progress.complete(Phase::Runtime);

    // The cache is an optimization only: every failure below is non-fatal and
    // falls back to a plain build.
    let cache = if options.no_cache {
        None
    } else {
        BuildCache::open()
    };
    let key = cache.as_ref().map(|_| {
        cache_key(
            &source,
            &options.file,
            &runtime,
            &flavor_cache_key(flavor.as_ref()),
        )
    });
    let mut cache_state = if options.no_cache {
        CacheState::Off
    } else if cache.is_none() || key.is_none() {
        CacheState::Unavailable
    } else {
        CacheState::Miss
    };
    if verbose {
        match (&cache, &key, options.no_cache) {
            (_, _, true) => eprintln!("tea: {command}: cache disabled"),
            (Some(_), Some(key), _) => eprintln!("tea: {command}: cache key {key}"),
            _ => eprintln!("tea: {command}: cache unavailable"),
        }
    }

    let compiler = linker_name();
    let hot_functions = flavor
        .as_ref()
        .map(|flavor| flavor.function_count() as u64)
        .unwrap_or(0);
    let mut report = BuildReport {
        name: options
            .file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| options.file.display().to_string()),
        output: output.clone(),
        sources,
        program: program_stats,
        object_bytes: 0,
        binary_bytes: 0,
        read,
        frontend,
        codegen: Duration::ZERO,
        runtime_resolve,
        link: Duration::ZERO,
        total: Duration::ZERO,
        runtime: runtime.clone(),
        runtime_bytes: stats::file_len(&runtime),
        runtime_id: stats::runtime_fingerprint(&runtime),
        compiler,
        // Cranelift lowering is sequential: one compiler thread, plus the
        // optional renderer that never touches the compilation.
        threads: 1,
        peak_rss: None,
        flavor: options.flavor.clone(),
        hot_functions,
        cache: cache_state,
        cached: false,
    };

    if let (Some(cache), Some(key)) = (&cache, &key) {
        if cache.restore(key, &output) {
            cache_state = CacheState::Hit;
            report.cache = cache_state;
            report.cached = true;
            report.object_bytes = stats::file_len(&cache.object(key));
            report.binary_bytes = stats::file_len(&output);
            report.total = started.elapsed();
            report.peak_rss = stats::peak_rss_bytes();
            if verbose {
                eprintln!("tea: {command}: cache hit");
            }
            progress.finish();
            ui.finish_build(&report, quiet);
            return Ok(ExitCode::SUCCESS);
        }
        if verbose {
            eprintln!("tea: {command}: cache miss");
        }
    }

    progress.begin(Phase::Codegen);
    let codegen_start = Instant::now();
    let object = compile_object(&program, flavor.as_ref())
        .map_err(|error| CliError::new(2, format!("tea: internal codegen error: {error}")))?;
    let codegen = codegen_start.elapsed();
    progress.complete(Phase::Codegen);
    progress.set_object_bytes(object.len() as u64);
    if verbose {
        eprintln!("tea: {command}: codegen {:.1} ms", millis(codegen));
    }

    // The guard removes the temporary object on every exit path, including
    // compiler/linker failures and write errors.
    let temporary = create_temp_object(&object)?;

    if let (Some(cache), Some(key)) = (&cache, &key) {
        cache.store_object(key, &object);
        let cached_binary = cache.binary(key);
        let staging = cache.staging(key);
        // Linking into the cache is best effort: if it fails (for example a
        // read-only cache) the plain build below still produces the output and
        // reports the linker diagnostics. A genuine link error therefore only
        // fails the command through the direct attempt.
        progress.begin(Phase::Link);
        let link_start = Instant::now();
        if run_linker(&temporary.path, &runtime, &staging).is_ok() {
            report.link += link_start.elapsed();
            if verbose {
                eprintln!(
                    "tea: {command}: link {:.1} ms (cache)",
                    millis(link_start.elapsed())
                );
            }
            if fs::rename(&staging, &cached_binary).is_ok() {
                if fs::copy(&cached_binary, &output).is_ok() {
                    make_executable(&output)?;
                    report.codegen = codegen;
                    report.object_bytes = object.len() as u64;
                    report.binary_bytes = stats::file_len(&output);
                    report.total = started.elapsed();
                    report.peak_rss = stats::peak_rss_bytes();
                    progress.complete(Phase::Link);
                    progress.set_binary_bytes(report.binary_bytes);
                    progress.finish();
                    ui.finish_build(&report, quiet);
                    return Ok(ExitCode::SUCCESS);
                }
            } else {
                let _ = fs::remove_file(&staging);
            }
        } else {
            report.link += link_start.elapsed();
            let _ = fs::remove_file(&staging);
        }
        // Cache publication failed; fall through to the direct link.
    }

    progress.begin(Phase::Link);
    let link_start = Instant::now();
    if let Err(failure) = run_linker(&temporary.path, &runtime, &output) {
        progress.finish();
        return Err(report_link_failure(failure, &output));
    }
    report.link += link_start.elapsed();
    if verbose {
        eprintln!(
            "tea: {command}: link {:.1} ms",
            millis(link_start.elapsed())
        );
    }
    make_executable(&output)?;
    report.codegen = codegen;
    report.object_bytes = object.len() as u64;
    report.binary_bytes = stats::file_len(&output);
    report.total = started.elapsed();
    report.peak_rss = stats::peak_rss_bytes();
    progress.complete(Phase::Link);
    progress.set_binary_bytes(report.binary_bytes);
    progress.finish();
    ui.finish_build(&report, quiet);
    Ok(ExitCode::SUCCESS)
}

fn millis(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Compiles the program, passing the flavor's hot counts when one is selected.
fn compile_object(
    program: &hydro_ir::Program,
    flavor: Option<&profile::Flavor>,
) -> Result<Vec<u8>, hydro_codegen::CodegenError> {
    match flavor {
        None => hydro_codegen::compile_object(program),
        Some(flavor) => {
            let options = hydro_codegen::CodegenOptions {
                collect_profile: false,
                hot_functions: flavor.hot_functions(),
            };
            hydro_codegen::compile_object_with_options(program, &options)
        }
    }
}

/// Stable representation of a flavor for the build cache key.
fn flavor_cache_key(flavor: Option<&profile::Flavor>) -> String {
    match flavor {
        None => String::new(),
        Some(flavor) => {
            let mut key = flavor.name.clone();
            for (function, count) in &flavor.functions {
                key.push('\n');
                key.push_str(function);
                key.push('\t');
                key.push_str(&count.to_string());
            }
            key
        }
    }
}

/// Read/write access to `.tea/cache`.
struct BuildCache {
    directory: PathBuf,
    process_id: u32,
}

impl BuildCache {
    /// Opens the cache, creating it if needed; `None` when unavailable.
    fn open() -> Option<BuildCache> {
        let directory = PathBuf::from(CACHE_DIR);
        fs::create_dir_all(&directory).ok()?;
        Some(BuildCache {
            directory,
            process_id: std::process::id(),
        })
    }

    fn object(&self, key: &str) -> PathBuf {
        self.directory.join(format!("{key}.o"))
    }

    fn binary(&self, key: &str) -> PathBuf {
        self.directory.join(format!("{key}.bin"))
    }

    fn staging(&self, key: &str) -> PathBuf {
        self.directory
            .join(format!("{key}.bin.{}.tmp", self.process_id))
    }

    /// Copies a cached binary to `output`; returns `false` on a cache miss or
    /// any cache-side failure.
    fn restore(&self, key: &str, output: &Path) -> bool {
        let binary = self.binary(key);
        if !binary.is_file() {
            return false;
        }
        if fs::copy(&binary, output).is_err() {
            return false;
        }
        make_executable(output).is_ok()
    }

    /// Writes the object file; failures are deliberately ignored.
    fn store_object(&self, key: &str, bytes: &[u8]) {
        let target = self.object(key);
        let temporary = self
            .directory
            .join(format!("{key}.o.{}.tmp", self.process_id));
        if fs::write(&temporary, bytes).is_ok() && fs::rename(&temporary, &target).is_ok() {
            return;
        }
        let _ = fs::remove_file(&temporary);
    }
}

/// Directory names that never contain an importable module for the entry.
const IGNORED_MODULE_DIRS: [&str; 3] = ["target", ".tea", "__pycache__"];

/// Derives a deterministic cache key from everything that affects the linked
/// binary: source text, the Python modules reachable from the entry, build
/// profile, toolchain version and the identity of the runtime archive.
/// `DefaultHasher` is process-stable and needs no extra dependency; the cache
/// is a local optimization, not a shared artifact store.
fn cache_key(source: &str, entry: &Path, runtime: &Path, flavor: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    b"tea-build-cache-v3".hash(&mut hasher);
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    // Cache entries contain code generated by this exact executable. A
    // frontend/codegen change without a version bump must not reuse them, so
    // fold the compiler binary's size and mtime into the key.
    if let Ok(executable) = std::env::current_exe() {
        if let Ok(metadata) = fs::metadata(executable) {
            metadata.len().hash(&mut hasher);
            if let Ok(modified) = metadata.modified() {
                if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                    duration.as_nanos().hash(&mut hasher);
                }
            }
        }
    }
    env::consts::ARCH.hash(&mut hasher);
    env::consts::OS.hash(&mut hasher);
    // Cache entries are per toolchain profile; a future debug/release split
    // must never collide with the default AOT profile.
    "aot".hash(&mut hasher);
    // Hot-function hints change the emitted object even for identical source.
    flavor.hash(&mut hasher);
    source.hash(&mut hasher);
    // `check_file` resolves imports relative to the entry, so every module in
    // the entry's directory tree can change the compiled program.
    for (relative, contents) in module_files(entry_root(entry)) {
        relative.hash(&mut hasher);
        contents.hash(&mut hasher);
    }
    if let Ok(metadata) = fs::metadata(runtime) {
        metadata.len().hash(&mut hasher);
        if let Ok(modified) = metadata.modified() {
            if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                duration.as_nanos().hash(&mut hasher);
            }
        }
    }
    format!("{:016x}", hasher.finish())
}

/// Directory the entry's imports are resolved against.
fn entry_root(entry: &Path) -> &Path {
    match entry.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// All `.py` files below `root`, sorted by relative path, ignoring hidden
/// entries and build/cache directories. A file that cannot be read is kept as
/// `None`: its path still separates cache entries while the build proceeds.
fn module_files(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    fn walk(root: &Path, directory: &Path, files: &mut Vec<(String, Option<Vec<u8>>)>) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || IGNORED_MODULE_DIRS.contains(&name.as_ref()) {
                continue;
            }
            // Symlinks are skipped so a cycle cannot make the scan hang.
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                walk(root, &path, files);
            } else if file_type.is_file() && path.extension().is_some_and(|ext| ext == "py") {
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                files.push((relative, fs::read(&path).ok()));
            }
        }
    }

    let mut files = Vec::new();
    walk(root, root, &mut files);
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

/// Default output path: the input file stem, relative to the current directory.
fn default_output(file: &Path) -> PathBuf {
    match file.file_stem() {
        Some(stem) if !stem.is_empty() => PathBuf::from(stem),
        _ => PathBuf::from("a.out"),
    }
}

fn resolve_runtime_lib(explicit: Option<&Path>) -> Result<PathBuf, CliError> {
    if let Some(path) = explicit {
        return if path.is_file() {
            Ok(path.to_path_buf())
        } else {
            Err(runtime_lib_error(Some(path), None))
        };
    }

    if let Some(value) = env::var_os("HYDRO_RUNTIME_LIB").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(runtime_lib_error(Some(&path), None))
        };
    }

    // The embedded archive is preferred over disk candidates: it belongs to
    // this exact tea build. A failed extraction (for example a read-only
    // cache) still lets a separately installed archive work.
    let mut embedded_error = None;
    if let Some(runtime) = embedded_runtime::embedded() {
        match embedded_runtime::extract() {
            Ok(path) => return Ok(path),
            Err(error) => embedded_error = Some((runtime.hash.to_string(), error)),
        }
    }

    let candidates = runtime_lib_candidates();
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(runtime_lib_error(None, embedded_error.as_ref()))
}

/// Default locations searched for `libhydro_runtime.a`, in priority order.
fn runtime_lib_candidates() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(directory) = env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
    {
        candidates.push(directory.join(RUNTIME_LIB_NAME));
    }
    if let Ok(directory) = env::current_dir() {
        candidates.push(
            directory
                .join("target")
                .join("debug")
                .join(RUNTIME_LIB_NAME),
        );
        candidates.push(
            directory
                .join("target")
                .join("release")
                .join(RUNTIME_LIB_NAME),
        );
    }
    candidates
}

/// Runtime library path reported by `doctor` plus whether it exists.
///
/// Unlike [`resolve_runtime_lib`] this never fails and never extracts: a
/// report must work even on a machine where no staticlib was built yet.
pub(crate) fn runtime_lib_status() -> (PathBuf, bool) {
    if let Some(value) = env::var_os("HYDRO_RUNTIME_LIB").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(value);
        let found = path.is_file();
        return (path, found);
    }

    if let Some(runtime) = embedded_runtime::embedded() {
        let path = embedded_runtime::cache_path(runtime.hash);
        let found = path.is_file();
        return (path, found);
    }

    let candidates = runtime_lib_candidates();
    for candidate in &candidates {
        if candidate.is_file() {
            return (candidate.clone(), true);
        }
    }
    (
        candidates
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from(RUNTIME_LIB_NAME)),
        false,
    )
}

/// Whether `resolve_runtime_lib` would use the embedded archive (rather than
/// an explicit path or a separately installed library).
pub(crate) fn embedded_runtime_active() -> bool {
    embedded_runtime::embedded().is_some()
        && env::var_os("HYDRO_RUNTIME_LIB")
            .filter(|value| !value.is_empty())
            .is_none()
}

fn runtime_lib_error(path: Option<&Path>, embedded_error: Option<&(String, String)>) -> CliError {
    let message = match path {
        Some(path) => format!(
            "tea: runtime library not found at '{}'; build it with \
             `cargo build --release -p hydro-runtime` or pass --runtime-lib <PATH>",
            path.display()
        ),
        None => {
            let embedded = match embedded_error {
                Some((hash, error)) => {
                    format!("; the embedded runtime {hash} could not be extracted: {error}")
                }
                None if embedded_runtime::embedded().is_none() => {
                    String::from("; this build has no embedded runtime (built with TEA_SKIP_EMBED)")
                }
                None => String::new(),
            };
            format!(
                "tea: cannot find '{RUNTIME_LIB_NAME}'{embedded}; build it with \
                 `cargo build --release -p hydro-runtime` or pass --runtime-lib <PATH>"
            )
        }
    };
    CliError::new(2, message)
}

/// Temporary object file that is removed when dropped.
struct TempObject {
    path: PathBuf,
}

impl Drop for TempObject {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn create_temp_object(bytes: &[u8]) -> Result<TempObject, CliError> {
    let directory = env::temp_dir();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut last_collision = None;

    for attempt in 0..32u32 {
        let path = directory.join(format!(
            "tea-{}-{}-{}.o",
            std::process::id(),
            nanos,
            attempt
        ));
        // `create_new` guarantees we never clobber another process's object.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let temporary = TempObject { path };
                file.write_all(bytes).map_err(|error| {
                    CliError::new(
                        2,
                        format!(
                            "tea: cannot write temporary object '{}': {error}",
                            temporary.path.display()
                        ),
                    )
                })?;
                return Ok(temporary);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
            }
            Err(error) => {
                return Err(CliError::new(
                    2,
                    format!(
                        "tea: cannot create temporary object '{}': {error}",
                        path.display()
                    ),
                ))
            }
        }
    }

    let detail = last_collision
        .map(|error| format!(": {error}"))
        .unwrap_or_default();
    Err(CliError::new(
        2,
        format!(
            "tea: cannot create a unique temporary object in '{}'{detail}",
            directory.display()
        ),
    ))
}

/// A linker invocation that did not produce a binary.
struct LinkFailure {
    compiler: OsString,
    detail: LinkFailureDetail,
}

enum LinkFailureDetail {
    /// The compiler binary could not be started.
    Spawn(io::Error),
    /// The compiler ran and failed; `stderr` is already decoded.
    Status { stderr: String, status: String },
}

/// The linker executable (`CC`, default `cc`).
fn linker_name() -> String {
    linker_command().to_string_lossy().into_owned()
}

fn linker_command() -> OsString {
    match env::var_os("CC").filter(|value| !value.is_empty()) {
        Some(value) => value,
        None => OsString::from("cc"),
    }
}

/// Runs the C compiler. Diagnostics are returned instead of printed so the
/// cache path can retry a direct link without duplicating compiler output.
fn run_linker(object: &Path, runtime: &Path, output: &Path) -> Result<(), LinkFailure> {
    let compiler = linker_command();

    let mut command = Command::new(&compiler);
    command.arg(object).arg(runtime).arg("-o").arg(output);
    // Extensions loaded at run time resolve the CPython C API against the
    // process image, so the executable must export its dynamic symbols. The
    // abi3 extension itself needs no `libpython`: the interpreter symbols it
    // uses are already present in this process.
    if cfg!(target_os = "linux") {
        command.arg("-Wl,--export-dynamic");
    }
    command
        .arg("-lpthread")
        .arg("-ldl")
        .arg("-lm")
        .arg("-lz")
        .arg("-lsqlite3")
        .arg("-lexpat")
        .arg("-lbz2")
        .arg("-llzma")
        .arg("-lgdbm")
        .arg("-lgdbm_compat")
        .arg("-lzstd");

    let result = command.output().map_err(|error| LinkFailure {
        compiler: compiler.clone(),
        detail: LinkFailureDetail::Spawn(error),
    })?;

    if result.status.success() {
        return Ok(());
    }

    let status = match result.status.code() {
        Some(code) => format!("exit code {code}"),
        None => "terminated by a signal".to_string(),
    };
    Err(LinkFailure {
        compiler,
        detail: LinkFailureDetail::Status {
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
            status,
        },
    })
}

/// Prints a linker failure and returns the toolchain exit code.
fn report_link_failure(failure: LinkFailure, output: &Path) -> CliError {
    let compiler = failure.compiler.to_string_lossy().into_owned();
    match failure.detail {
        LinkFailureDetail::Spawn(error) => CliError::new(
            2,
            format!("tea: failed to run C compiler '{compiler}': {error}"),
        ),
        LinkFailureDetail::Status { stderr, status } => {
            if !stderr.is_empty() {
                if stderr.ends_with('\n') {
                    eprint!("{stderr}");
                } else {
                    eprintln!("{stderr}");
                }
            }
            eprintln!(
                "tea: C compiler '{compiler}' failed while linking '{}' ({status})",
                output.display()
            );
            CliError::silent(2)
        }
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), CliError> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path).map_err(|error| {
        CliError::new(2, format!("tea: cannot stat '{}': {error}", path.display()))
    })?;
    let mut permissions = metadata.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    fs::set_permissions(path, permissions).map_err(|error| {
        CliError::new(
            2,
            format!("tea: cannot mark '{}' executable: {error}", path.display()),
        )
    })
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), CliError> {
    Ok(())
}
