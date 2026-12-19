//! Parsing of the flags shared by the subcommands.

use std::ffi::OsString;
use std::path::PathBuf;

use super::diag;
use super::CliError;

/// Amount of non-error status the CLI prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verbosity {
    /// Suppress non-error status output.
    Quiet,
    Normal,
    /// Print phase timings, cache decisions and extra command detail.
    Verbose,
}

impl Verbosity {
    pub(crate) fn is_quiet(self) -> bool {
        self == Verbosity::Quiet
    }

    pub(crate) fn is_verbose(self) -> bool {
        self == Verbosity::Verbose
    }
}

/// Options accepted before the command name (or its first path).
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlobalOptions {
    pub(crate) verbosity: Verbosity,
    pub(crate) color: diag::ColorMode,
}

impl Default for GlobalOptions {
    fn default() -> GlobalOptions {
        GlobalOptions {
            verbosity: Verbosity::Normal,
            color: diag::ColorMode::Auto,
        }
    }
}

/// Consume leading global `--verbose`, `--quiet`, `--color` and `--no-color`
/// flags.
pub(crate) fn parse_global(args: &[OsString]) -> Result<(GlobalOptions, Vec<OsString>), CliError> {
    let mut options = GlobalOptions::default();
    let mut index = 0;
    while index < args.len() {
        let text = args[index].to_string_lossy();
        if let Some(result) = apply_verbosity(text.as_ref(), &mut options.verbosity, "tea") {
            result?;
            index += 1;
            continue;
        }
        match text.as_ref() {
            "--no-color" => {
                options.color = diag::ColorMode::Never;
                index += 1;
            }
            "--no-ui" => {
                crate::cli::ui::request_no_ui();
                index += 1;
            }
            "--color" => {
                let value = args.get(index + 1).ok_or_else(|| {
                    CliError::usage(
                        "tea: option '--color' requires a value (auto, always or never)",
                    )
                })?;
                options.color = parse_color_value(&value.to_string_lossy())?;
                index += 2;
            }
            other => {
                let Some(value) = other.strip_prefix("--color=") else {
                    break;
                };
                options.color = parse_color_value(value)?;
                index += 1;
            }
        }
    }
    Ok((options, args[index..].to_vec()))
}

/// Parse the value of `--color`.
pub(crate) fn parse_color_value(value: &str) -> Result<diag::ColorMode, CliError> {
    match value {
        "auto" => Ok(diag::ColorMode::Auto),
        "always" => Ok(diag::ColorMode::Always),
        "never" => Ok(diag::ColorMode::Never),
        invalid => Err(CliError::usage(format!(
            "tea: invalid value for '--color': '{invalid}' (expected auto, always or never)"
        ))),
    }
}

/// Applies a `--verbose`/`--quiet` flag and reports whether it was one.
pub(crate) fn apply_verbosity(
    text: &str,
    verbosity: &mut Verbosity,
    command: &str,
) -> Option<Result<(), CliError>> {
    let requested = match text {
        "--verbose" => Verbosity::Verbose,
        "--quiet" => Verbosity::Quiet,
        _ => return None,
    };
    Some(match *verbosity {
        Verbosity::Normal => {
            *verbosity = requested;
            Ok(())
        }
        current if current == requested => Ok(()),
        _ => Err(CliError::usage(if command == "tea" {
            "tea: '--verbose' and '--quiet' cannot be used together".to_string()
        } else {
            format!("tea: {command}: '--verbose' and '--quiet' cannot be used together")
        })),
    })
}

/// Applies a diagnostic-related flag and reports whether it was one.
///
/// Returns `None` for unrelated arguments; unsupported values are usage errors.
pub(crate) fn apply_diag_flag(
    text: &str,
    options: &mut diag::Options,
    command: &str,
) -> Option<Result<(), CliError>> {
    if let Some(result) = apply_verbosity(text, &mut options.verbosity, command) {
        return Some(result);
    }
    match text {
        "--json" => {
            options.json = true;
            Some(Ok(()))
        }
        "--no-ui" => {
            options.no_ui = true;
            Some(Ok(()))
        }
        "--stats" => {
            options.stats = true;
            Some(Ok(()))
        }
        "--no-color" => {
            options.color = diag::ColorMode::Never;
            Some(Ok(()))
        }
        "--color" => Some(Err(CliError::usage(format!(
            "tea: {command}: option '--color' requires a value (auto, always or never)"
        )))),
        _ => {
            let value = text.strip_prefix("--color=")?;
            Some(match value {
                "auto" => {
                    options.color = diag::ColorMode::Auto;
                    Ok(())
                }
                "always" => {
                    options.color = diag::ColorMode::Always;
                    Ok(())
                }
                "never" => {
                    options.color = diag::ColorMode::Never;
                    Ok(())
                }
                invalid => Err(CliError::usage(format!(
                    "tea: {command}: invalid value for '--color': '{invalid}' \
                     (expected auto, always or never)"
                ))),
            })
        }
    }
}

/// Parse the arguments of commands that take exactly one source file and no
/// program arguments: `check`, `gc` and the hidden `__spawn`; `--` is allowed.
///
/// `allow_semantics` enables `--use-hydro-semantics`; other commands reject it
/// instead of silently ignoring it.
pub(crate) fn parse_single_source(
    args: &[OsString],
    command: &str,
    allow_semantics: bool,
    verbosity: Verbosity,
) -> Result<(PathBuf, diag::Options), CliError> {
    let mut file: Option<PathBuf> = None;
    let mut positional_only = false;
    let mut options = diag::Options {
        verbosity,
        ..diag::Options::default()
    };
    for arg in args {
        let text = arg.to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if text == "--use-hydro-semantics" {
                if allow_semantics {
                    options.use_hydro_semantics = true;
                    continue;
                }
                return Err(CliError::usage(format!(
                    "tea: {command}: '--use-hydro-semantics' is not supported by this command"
                )));
            }
            if let Some(result) = apply_diag_flag(text.as_ref(), &mut options, command) {
                result?;
                continue;
            }
            return Err(CliError::usage(format!(
                "tea: {command}: unsupported option '{text}'"
            )));
        }
        if file.is_some() {
            return Err(CliError::usage(format!(
                "tea: {command}: unexpected argument '{text}'"
            )));
        }
        file = Some(PathBuf::from(arg.as_os_str()));
    }
    let file =
        file.ok_or_else(|| CliError::usage(format!("tea: {command}: missing source file")))?;
    Ok((file, options))
}

/// Parse the arguments of `infuse`: one source file followed by program arguments.
///
/// Diagnostic flags are only recognized before the source file; the first
/// positional argument selects the file and every later token, including `--`,
/// is forwarded to the program verbatim. `run -- file.py a` works as well.
#[allow(dead_code)] // Exercised by the argument-parser unit tests; infuse uses parse_run_args.
pub(crate) fn parse_source_and_args(
    args: &[OsString],
    command: &str,
    verbosity: Verbosity,
) -> Result<(PathBuf, diag::Options, Vec<String>), CliError> {
    let (file, options, program_args, _) = parse_run_args(args, command, verbosity)?;
    Ok((file, options, program_args))
}

/// Like [`parse_source_and_args`], but also reports `--interpret`.
///
/// `--interpret` selects the IR tree-walk interpreter instead of the JIT; it
/// is only recognized before the source file, like the diagnostic flags.
pub(crate) fn parse_run_args(
    args: &[OsString],
    command: &str,
    verbosity: Verbosity,
) -> Result<(PathBuf, diag::Options, Vec<String>, bool), CliError> {
    let mut file: Option<PathBuf> = None;
    let mut program_args = Vec::new();
    let mut positional_only = false;
    let mut interpret = false;
    let mut options = diag::Options {
        verbosity,
        ..diag::Options::default()
    };
    for arg in args {
        if file.is_some() {
            program_args.push(arg.to_string_lossy().into_owned());
            continue;
        }
        let text = arg.to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && text == "--interpret" {
            interpret = true;
            continue;
        }
        if !positional_only && text == "--use-hydro-semantics" {
            options.use_hydro_semantics = true;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if let Some(result) = apply_diag_flag(text.as_ref(), &mut options, command) {
                result?;
                continue;
            }
            return Err(CliError::usage(format!(
                "tea: {command}: unsupported option '{text}'"
            )));
        }
        file = Some(PathBuf::from(arg.as_os_str()));
    }
    let file =
        file.ok_or_else(|| CliError::usage(format!("tea: {command}: missing source file")))?;
    Ok((file, options, program_args, interpret))
}

/// Options of `new`/`init`: one destination and the overwrite switch.
pub(crate) struct ProjectOptions {
    pub(crate) path: PathBuf,
    pub(crate) force: bool,
    pub(crate) use_hydro_semantics: bool,
    pub(crate) verbosity: Verbosity,
}

/// Parse `new <path> [--force]` / `init [path] [--force]`.
///
/// `path_required` is true for `new`; `init` defaults to the current directory.
pub(crate) fn parse_project(
    args: &[OsString],
    command: &str,
    path_required: bool,
    verbosity: Verbosity,
) -> Result<ProjectOptions, CliError> {
    let mut path: Option<PathBuf> = None;
    let mut force = false;
    // Hydro Semantics (with its folder structure and `.hy` sources) is the
    // default scaffold; `--plain` selects the minimal Python project.
    let mut use_hydro_semantics = true;
    let mut verbosity = verbosity;
    let mut positional_only = false;

    for arg in args {
        let text = arg.to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, command) {
                result?;
                continue;
            }
            match text.as_ref() {
                "--force" => {
                    force = true;
                    continue;
                }
                "--use-hydro-semantics" => {
                    use_hydro_semantics = true;
                    continue;
                }
                "--plain" => {
                    use_hydro_semantics = false;
                    continue;
                }
                other => {
                    return Err(CliError::usage(format!(
                        "tea: {command}: unsupported option '{other}'"
                    )))
                }
            }
        }
        if path.is_some() {
            return Err(CliError::usage(format!(
                "tea: {command}: unexpected argument '{text}'"
            )));
        }
        path = Some(PathBuf::from(arg.as_os_str()));
    }

    let path = match path {
        Some(path) => path,
        None if path_required => {
            return Err(CliError::usage(format!(
                "tea: {command}: missing destination path"
            )))
        }
        None => PathBuf::from("."),
    };
    Ok(ProjectOptions {
        path,
        force,
        use_hydro_semantics,
        verbosity,
    })
}

/// Parse the arguments of a command that accepts a list of paths.
///
/// Positional paths default to the current directory. Diagnostic flags are
/// accepted so callers can forward them to the compiler; `--check` is only
/// accepted when `allow_check` is set.
#[derive(Debug)]
pub(crate) struct ScanOptions {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) diagnostics: diag::Options,
    pub(crate) check: bool,
}

pub(crate) fn parse_scan(
    args: &[OsString],
    command: &str,
    allow_check: bool,
    allow_semantics: bool,
    verbosity: Verbosity,
) -> Result<ScanOptions, CliError> {
    let mut paths = Vec::new();
    let mut diagnostics = diag::Options {
        verbosity,
        ..diag::Options::default()
    };
    let mut check = false;
    let mut positional_only = false;

    for arg in args {
        let text = arg.to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if allow_check && text == "--check" {
                check = true;
                continue;
            }
            if text == "--use-hydro-semantics" {
                if allow_semantics {
                    diagnostics.use_hydro_semantics = true;
                    continue;
                }
                return Err(CliError::usage(format!(
                    "tea: {command}: '--use-hydro-semantics' is not supported by this command"
                )));
            }
            if let Some(result) = apply_diag_flag(text.as_ref(), &mut diagnostics, command) {
                result?;
                continue;
            }
            return Err(CliError::usage(format!(
                "tea: {command}: unsupported option '{text}'"
            )));
        }
        paths.push(PathBuf::from(arg.as_os_str()));
    }

    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    Ok(ScanOptions {
        paths,
        diagnostics,
        check,
    })
}

/// Options of `tea install`.
#[derive(Debug)]
pub(crate) struct InstallOptions {
    /// The wheel to unpack.
    pub(crate) wheel: PathBuf,
    /// `--target DIR`; `None` selects `VIRTUAL_ENV` or `.tea/site-packages`.
    pub(crate) target: Option<PathBuf>,
    pub(crate) verbosity: Verbosity,
}

/// Parse `tea install <wheel.whl> [--target DIR]`.
///
/// The wheel is the only positional argument; `--target` accepts both
/// `--target DIR` and `--target=DIR`.
pub(crate) fn parse_install(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<InstallOptions, CliError> {
    let mut wheel: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut verbosity = verbosity;
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        let text = args[index].to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, "install") {
                result?;
                index += 1;
                continue;
            }
            match text.as_ref() {
                "--target" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage("tea: install: option '--target' requires a directory")
                    })?;
                    if value.to_string_lossy().is_empty() {
                        return Err(CliError::usage(
                            "tea: install: option '--target' requires a non-empty directory",
                        ));
                    }
                    target = Some(PathBuf::from(value.as_os_str()));
                    index += 2;
                    continue;
                }
                other => {
                    if let Some(value) = other.strip_prefix("--target=") {
                        if value.is_empty() {
                            return Err(CliError::usage(
                                "tea: install: option '--target' requires a non-empty directory",
                            ));
                        }
                        target = Some(PathBuf::from(value));
                        index += 1;
                        continue;
                    }
                    return Err(CliError::usage(format!(
                        "tea: install: unsupported option '{other}'"
                    )));
                }
            }
        }
        if wheel.is_some() {
            return Err(CliError::usage(format!(
                "tea: install: unexpected argument '{text}'"
            )));
        }
        wheel = Some(PathBuf::from(args[index].as_os_str()));
        index += 1;
    }

    let wheel = wheel.ok_or_else(|| CliError::usage("tea: install: missing wheel file"))?;
    Ok(InstallOptions {
        wheel,
        target,
        verbosity,
    })
}

/// Parse `clean [--dry-run]` and the global verbosity switches.
pub(crate) fn parse_clean(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<(bool, Verbosity), CliError> {
    let mut dry_run = false;
    let mut verbosity = verbosity;
    for arg in args {
        let text = arg.to_string_lossy();
        if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, "clean") {
            result?;
            continue;
        }
        match text.as_ref() {
            "--dry-run" => dry_run = true,
            other => {
                return Err(CliError::usage(format!(
                    "tea: clean: unsupported option '{other}'"
                )))
            }
        }
    }
    Ok((dry_run, verbosity))
}

/// Options of `tea update`.
#[derive(Debug)]
pub(crate) struct UpdateOptions {
    /// Packages to upgrade; empty upgrades every dependency.
    pub(crate) packages: Vec<String>,
    /// Resolve and report the changes without writing the lockfile.
    pub(crate) dry_run: bool,
    /// Update `uv.lock` but leave the environment alone.
    pub(crate) no_sync: bool,
    pub(crate) verbosity: Verbosity,
}

/// Parse `tea update [PACKAGE...] [--dry-run] [--no-sync]`.
///
/// Every positional argument is a package name; an empty list upgrades the
/// whole lockfile with `uv lock --upgrade`.
pub(crate) fn parse_update(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<UpdateOptions, CliError> {
    let mut packages = Vec::new();
    let mut dry_run = false;
    let mut no_sync = false;
    let mut verbosity = verbosity;
    let mut positional_only = false;

    for arg in args {
        let text = arg.to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            if let Some(result) = apply_verbosity(text.as_ref(), &mut verbosity, "update") {
                result?;
                continue;
            }
            match text.as_ref() {
                "--dry-run" => {
                    dry_run = true;
                    continue;
                }
                "--no-sync" => {
                    no_sync = true;
                    continue;
                }
                other => {
                    return Err(CliError::usage(format!(
                        "tea: update: unsupported option '{other}'"
                    )))
                }
            }
        }
        packages.push(text.into_owned());
    }

    Ok(UpdateOptions {
        packages,
        dry_run,
        no_sync,
        verbosity,
    })
}

/// Options of `tea upgrade`.
#[derive(Debug)]
pub(crate) struct UpgradeOptions {
    /// Also consider prereleases.
    pub(crate) beta: bool,
    /// Report whether an update exists without modifying anything.
    pub(crate) check: bool,
    /// Pin a specific release tag.
    pub(crate) version: Option<String>,
    /// Reinstall or downgrade even when the version is not newer.
    pub(crate) force: bool,
    /// Show what would happen without downloading or replacing anything.
    pub(crate) dry_run: bool,
    pub(crate) verbosity: Verbosity,
}

/// Parse `tea upgrade [--beta] [--check] [--version TAG] [--force] [--dry-run]`.
pub(crate) fn parse_upgrade(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<UpgradeOptions, CliError> {
    let mut options = UpgradeOptions {
        beta: false,
        check: false,
        version: None,
        force: false,
        dry_run: false,
        verbosity,
    };
    let mut index = 0;

    while index < args.len() {
        let text = args[index].to_string_lossy();
        index += 1;
        if let Some(result) = apply_verbosity(text.as_ref(), &mut options.verbosity, "upgrade") {
            result?;
            continue;
        }
        match text.as_ref() {
            "--beta" => options.beta = true,
            "--check" => options.check = true,
            "--force" => options.force = true,
            "--dry-run" => options.dry_run = true,
            "--version" => {
                let value = args.get(index).ok_or_else(|| {
                    CliError::usage("tea: upgrade: option '--version' requires a release tag")
                })?;
                let tag = value.to_string_lossy().into_owned();
                if tag.is_empty() {
                    return Err(CliError::usage(
                        "tea: upgrade: option '--version' requires a non-empty release tag",
                    ));
                }
                options.version = Some(tag);
                index += 1;
            }
            other => {
                if let Some(value) = other.strip_prefix("--version=") {
                    if value.is_empty() {
                        return Err(CliError::usage(
                            "tea: upgrade: option '--version' requires a non-empty release tag",
                        ));
                    }
                    options.version = Some(value.to_string());
                } else {
                    return Err(CliError::usage(format!(
                        "tea: upgrade: unsupported option '{other}'"
                    )));
                }
            }
        }
    }

    Ok(options)
}

pub(crate) struct BuildOptions {
    /// Explicit source file; `None` builds the whole `hydro.toml` application.
    pub(crate) file: Option<PathBuf>,
    pub(crate) output: Option<PathBuf>,
    pub(crate) runtime_lib: Option<PathBuf>,
    pub(crate) no_cache: bool,
    pub(crate) flavor: Option<String>,
    pub(crate) diagnostics: diag::Options,
}

pub(crate) fn parse_build(
    args: &[OsString],
    command: &str,
    verbosity: Verbosity,
) -> Result<BuildOptions, CliError> {
    let mut file: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut runtime_lib: Option<PathBuf> = None;
    let mut no_cache = false;
    let mut flavor: Option<String> = None;
    let mut diagnostics = diag::Options {
        verbosity,
        ..diag::Options::default()
    };
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        let text = args[index].to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if !positional_only {
            match text.as_ref() {
                "--no-cache" => {
                    no_cache = true;
                    index += 1;
                    continue;
                }
                "-o" | "--output" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage(format!(
                            "tea: {command}: option '{text}' requires an output path"
                        ))
                    })?;
                    output = Some(PathBuf::from(value.as_os_str()));
                    index += 2;
                    continue;
                }
                "--runtime-lib" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage(format!(
                            "tea: {command}: option '--runtime-lib' requires a path"
                        ))
                    })?;
                    runtime_lib = Some(PathBuf::from(value.as_os_str()));
                    index += 2;
                    continue;
                }
                "--flavor" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage(format!(
                            "tea: {command}: option '--flavor' requires a flavor name"
                        ))
                    })?;
                    let name = value.to_string_lossy().into_owned();
                    validate_flavor_name(&name, command)?;
                    flavor = Some(name);
                    index += 2;
                    continue;
                }
                other if other.starts_with('-') && other != "-" => {
                    if other == "--use-hydro-semantics" {
                        diagnostics.use_hydro_semantics = true;
                        index += 1;
                        continue;
                    }
                    if let Some(name) = other.strip_prefix("--flavor=") {
                        let name = name.to_string();
                        validate_flavor_name(&name, command)?;
                        flavor = Some(name);
                        index += 1;
                        continue;
                    }
                    if let Some(result) = apply_diag_flag(other, &mut diagnostics, command) {
                        result?;
                        index += 1;
                        continue;
                    }
                    return Err(CliError::usage(format!(
                        "tea: {command}: unsupported option '{other}'"
                    )));
                }
                _ => {}
            }
        }
        if file.is_some() {
            return Err(CliError::usage(format!(
                "tea: {command}: unexpected argument '{}'",
                args[index].to_string_lossy()
            )));
        }
        file = Some(PathBuf::from(args[index].as_os_str()));
        index += 1;
    }

    Ok(BuildOptions {
        file,
        output,
        runtime_lib,
        no_cache,
        flavor,
        diagnostics,
    })
}

/// Rejects a flavor name that could not be used as a file name.
fn validate_flavor_name(name: &str, command: &str) -> Result<(), CliError> {
    crate::profile::validate_name(name)
        .map_err(|reason| CliError::usage(format!("tea: {command}: {reason}")))
}

/// Options of `tea steep`.
pub(crate) struct SteepOptions {
    /// The program to profile; absent for a merge-only invocation.
    pub(crate) file: Option<PathBuf>,
    pub(crate) flavor: String,
    /// Existing flavors summed into `flavor` before the run.
    pub(crate) merges: Vec<String>,
    /// Print the hottest functions after the summary.
    pub(crate) show: bool,
    pub(crate) program_args: Vec<String>,
    pub(crate) diagnostics: diag::Options,
}

/// Parse `tea steep [--flavor NAME] [--merge OTHER]... [--show] <file.py> [args...]`.
///
/// Options are only recognized before the source file; every later token is
/// forwarded to the program verbatim. `--merge` may be repeated and may omit
/// the source file entirely, which merges stored flavors without running.
pub(crate) fn parse_steep_args(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<SteepOptions, CliError> {
    let mut file: Option<PathBuf> = None;
    let mut flavor = crate::profile::DEFAULT_FLAVOR.to_string();
    let mut merges = Vec::new();
    let mut show = false;
    let mut program_args = Vec::new();
    let mut diagnostics = diag::Options {
        verbosity,
        ..diag::Options::default()
    };
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        if file.is_some() {
            program_args.push(args[index].to_string_lossy().into_owned());
            index += 1;
            continue;
        }
        let text = args[index].to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            match text.as_ref() {
                "--flavor" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage("tea: steep: option '--flavor' requires a flavor name")
                    })?;
                    let name = value.to_string_lossy().into_owned();
                    validate_flavor_name(&name, "steep")?;
                    flavor = name;
                    index += 2;
                    continue;
                }
                "--merge" => {
                    let value = args.get(index + 1).ok_or_else(|| {
                        CliError::usage("tea: steep: option '--merge' requires a flavor name")
                    })?;
                    let name = value.to_string_lossy().into_owned();
                    validate_flavor_name(&name, "steep")?;
                    merges.push(name);
                    index += 2;
                    continue;
                }
                "--show" => {
                    show = true;
                    index += 1;
                    continue;
                }
                "--use-hydro-semantics" => {
                    diagnostics.use_hydro_semantics = true;
                    index += 1;
                    continue;
                }
                other => {
                    if let Some(name) = other.strip_prefix("--flavor=") {
                        validate_flavor_name(name, "steep")?;
                        flavor = name.to_string();
                        index += 1;
                        continue;
                    }
                    if let Some(name) = other.strip_prefix("--merge=") {
                        validate_flavor_name(name, "steep")?;
                        merges.push(name.to_string());
                        index += 1;
                        continue;
                    }
                    if let Some(result) = apply_diag_flag(other, &mut diagnostics, "steep") {
                        result?;
                        index += 1;
                        continue;
                    }
                    return Err(CliError::usage(format!(
                        "tea: steep: unsupported option '{other}'"
                    )));
                }
            }
        }
        file = Some(PathBuf::from(args[index].as_os_str()));
        index += 1;
    }

    if file.is_none() && merges.is_empty() {
        return Err(CliError::usage("tea: steep: missing source file"));
    }
    Ok(SteepOptions {
        file,
        flavor,
        merges,
        show,
        program_args,
        diagnostics,
    })
}

/// Presentation and diagnostic options of the persistent interpreter
/// (`tea repl`, `tea -i`).
pub(crate) struct ReplOptions {
    /// Echo the value of a trailing top-level expression (`--no-echo`
    /// disables it).
    pub(crate) echo: bool,
    /// Print the version banner when the session is interactive
    /// (`--no-banner` disables it).
    pub(crate) banner: bool,
    /// Suppress the banner and prompts (`--quiet`, also a global flag).
    pub(crate) quiet: bool,
    pub(crate) diag: diag::Options,
}

impl ReplOptions {
    fn new(verbosity: Verbosity) -> ReplOptions {
        ReplOptions {
            echo: true,
            banner: true,
            quiet: verbosity.is_quiet(),
            diag: diag::Options {
                verbosity,
                ..diag::Options::default()
            },
        }
    }
}

/// Applies a REPL flag, including the diagnostic flags every command shares.
fn apply_repl_flag(
    text: &str,
    options: &mut ReplOptions,
    command: &str,
) -> Option<Result<(), CliError>> {
    match text {
        "--no-echo" => {
            options.echo = false;
            return Some(Ok(()));
        }
        "--no-banner" => {
            options.banner = false;
            return Some(Ok(()));
        }
        _ => {}
    }
    if text == "--use-hydro-semantics" {
        options.diag.use_hydro_semantics = true;
        return Some(Ok(()));
    }
    apply_diag_flag(text, &mut options.diag, command)
}

/// Parse `tea repl [--no-echo] [--no-banner] [--quiet] [diagnostic options]`.
pub(crate) fn parse_repl_args(
    args: &[OsString],
    command: &str,
    verbosity: Verbosity,
) -> Result<ReplOptions, CliError> {
    let mut options = ReplOptions::new(verbosity);
    for arg in args {
        let text = arg.to_string_lossy();
        match apply_repl_flag(text.as_ref(), &mut options, command) {
            Some(result) => result?,
            None => {
                return Err(CliError::usage(format!(
                    "tea: {command}: unexpected argument '{text}'"
                )))
            }
        }
    }
    options.quiet = options.diag.verbosity.is_quiet();
    Ok(options)
}

/// Source executed before an interactive session starts (`tea -i ...`).
pub(crate) enum Prelude {
    /// `-c <code>`: compile and run `code` from `<tea -c>`.
    Command(String),
    /// A script file, compiled and run before the REPL reads standard input.
    File(PathBuf),
}

/// A top-level `-c`/`-i` invocation, recognized before subcommand dispatch.
pub(crate) enum InterpreterRequest {
    /// `tea -c <code> [args...]`: run `code` and exit. `sys.argv[0]` is
    /// `-c`.
    Command {
        code: String,
        program_args: Vec<String>,
        /// Diagnostics and echo/banner settings; echo is off for `-c`.
        options: ReplOptions,
    },
    /// `tea -i [<file> | -c <code>] [args...]`: run the optional prelude and
    /// then enter the REPL with the same session.
    Interactive {
        prelude: Option<Prelude>,
        program_args: Vec<String>,
        options: ReplOptions,
    },
}

/// Recognizes `-c` and `-i` as the first argument after the global flags.
///
/// Returns `Ok(None)` for every other first argument so [`super::dispatch`]
/// can continue with the regular subcommands.
pub(crate) fn parse_interpreter_entry(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<Option<InterpreterRequest>, CliError> {
    let Some(first) = args.first() else {
        return Ok(None);
    };
    let first = first.to_string_lossy();
    match first.as_ref() {
        "-c" => {
            let code = args
                .get(1)
                .ok_or_else(|| CliError::usage("tea: -c: missing code"))?;
            let mut options = ReplOptions::new(verbosity);
            // `-c` is not interactive: expression values are not echoed.
            options.echo = false;
            Ok(Some(InterpreterRequest::Command {
                code: code.to_string_lossy().into_owned(),
                program_args: program_args(&args[2..]),
                options,
            }))
        }
        "-i" => Ok(Some(parse_interactive(&args[1..], verbosity)?)),
        _ => Ok(None),
    }
}

fn program_args(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

/// Parses the arguments after `tea -i`.
///
/// Flags come first, then either `-c <code>` or a script path; everything
/// after the code/script is a program argument. Without either, the session
/// starts empty.
fn parse_interactive(
    args: &[OsString],
    verbosity: Verbosity,
) -> Result<InterpreterRequest, CliError> {
    let mut options = ReplOptions::new(verbosity);
    let mut prelude = None;
    let mut program = Vec::new();
    let mut positional_only = false;
    let mut index = 0;
    while index < args.len() {
        let text = args[index].to_string_lossy();
        if !positional_only && text == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if !positional_only && text == "-c" {
            let code = args
                .get(index + 1)
                .ok_or_else(|| CliError::usage("tea: -i: option '-c' requires code"))?;
            prelude = Some(Prelude::Command(code.to_string_lossy().into_owned()));
            program = program_args(&args[index + 2..]);
            break;
        }
        if !positional_only && text.starts_with('-') && text != "-" {
            match apply_repl_flag(text.as_ref(), &mut options, "-i") {
                Some(result) => {
                    result?;
                    index += 1;
                    continue;
                }
                None => {
                    return Err(CliError::usage(format!(
                        "tea: -i: unsupported option '{text}'"
                    )))
                }
            }
        }
        prelude = Some(Prelude::File(PathBuf::from(args[index].as_os_str())));
        program = program_args(&args[index + 1..]);
        break;
    }
    options.quiet = options.diag.verbosity.is_quiet();
    Ok(InterpreterRequest::Interactive {
        prelude,
        program_args: program,
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_source_and_args, Verbosity};
    use std::path::PathBuf;

    fn args(values: &[&str]) -> Vec<std::ffi::OsString> {
        values.iter().map(std::ffi::OsString::from).collect()
    }

    #[test]
    fn run_accepts_interpret_before_source() {
        let input = args(&["--interpret", "--color=never", "a.py", "--interpret"]);
        let (file, _options, program_args, interpret) =
            super::parse_run_args(&input, "run", Verbosity::Normal).unwrap();
        assert_eq!(file, PathBuf::from("a.py"));
        assert_eq!(program_args, ["--interpret"]);
        assert!(interpret);
    }

    #[test]
    fn run_forwards_arguments_after_source() {
        let (file, options, program_args) =
            parse_source_and_args(&args(&["a.py", "--x", "-h"]), "run", Verbosity::Normal).unwrap();
        assert_eq!(file, PathBuf::from("a.py"));
        assert!(!options.json);
        assert_eq!(program_args, ["--x", "-h"]);
    }

    #[test]
    fn run_accepts_separator_before_source() {
        let (file, _, program_args) =
            parse_source_and_args(&args(&["--", "a.py", "--x"]), "run", Verbosity::Normal).unwrap();
        assert_eq!(file, PathBuf::from("a.py"));
        assert_eq!(program_args, ["--x"]);
    }

    #[test]
    fn run_requires_source_file() {
        let input = args(&["--json"]);
        let error = parse_source_and_args(&input, "run", Verbosity::Normal).unwrap_err();
        assert_eq!(error.code, 2);
        assert!(error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("missing source file"));
    }

    #[test]
    fn run_accepts_options_before_source() {
        let input = args(&["--json", "--color=never", "a.py", "--x"]);
        let (file, options, program_args) =
            parse_source_and_args(&input, "run", Verbosity::Normal).unwrap();
        assert_eq!(file, PathBuf::from("a.py"));
        assert!(options.json);
        assert_eq!(options.color, crate::cli::diag::ColorMode::Never);
        assert_eq!(program_args, ["--x"]);
    }

    #[test]
    fn run_rejects_unsupported_option_before_source() {
        let input = args(&["--bogus", "a.py"]);
        let error = parse_source_and_args(&input, "run", Verbosity::Normal).unwrap_err();
        assert_eq!(error.code, 2);
        assert!(error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("unsupported option '--bogus'"));
    }

    #[test]
    fn run_accepts_the_semantics_flag_before_the_source() {
        let input = args(&["--use-hydro-semantics", "a.py", "--use-hydro-semantics"]);
        let (file, options, program_args, _) =
            super::parse_run_args(&input, "infuse", Verbosity::Normal).unwrap();
        assert_eq!(file, PathBuf::from("a.py"));
        assert!(options.use_hydro_semantics);
        assert_eq!(program_args, ["--use-hydro-semantics"]);
    }

    #[test]
    fn test_scan_accepts_the_semantics_flag() {
        let options = super::parse_scan(
            &args(&["--use-hydro-semantics", "tests"]),
            "test",
            false,
            true,
            Verbosity::Normal,
        )
        .unwrap();
        assert!(options.diagnostics.use_hydro_semantics);
        assert_eq!(options.paths, [PathBuf::from("tests")]);
    }

    #[test]
    fn scan_rejects_the_semantics_flag_when_not_supported() {
        let error = super::parse_scan(
            &args(&["--use-hydro-semantics", "src"]),
            "fmt",
            true,
            false,
            Verbosity::Normal,
        )
        .unwrap_err();
        assert_eq!(error.code, 2);
        assert!(error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("'--use-hydro-semantics' is not supported"));
    }

    #[test]
    fn build_allows_a_project_without_a_source_file() {
        let options = super::parse_build(
            &args(&["--use-hydro-semantics"]),
            "build",
            Verbosity::Normal,
        )
        .unwrap();
        assert!(options.file.is_none());
        assert!(options.diagnostics.use_hydro_semantics);
    }

    #[test]
    fn project_parses_the_semantics_flag() {
        let options = super::parse_project(
            &args(&["--use-hydro-semantics", "demo"]),
            "init",
            false,
            Verbosity::Normal,
        )
        .unwrap();
        assert!(options.use_hydro_semantics);
        assert_eq!(options.path, PathBuf::from("demo"));
    }

    #[test]
    fn repl_accepts_the_semantics_flag() {
        let options =
            super::parse_repl_args(&args(&["--use-hydro-semantics"]), "repl", Verbosity::Normal)
                .unwrap();
        assert!(options.diag.use_hydro_semantics);
    }

    #[test]
    fn install_accepts_a_wheel_and_target() {
        let input = args(&["pkg-1.0-py3-none-any.whl", "--target", "/tmp/site"]);
        let options = super::parse_install(&input, Verbosity::Normal).unwrap();
        assert_eq!(options.wheel, PathBuf::from("pkg-1.0-py3-none-any.whl"));
        assert_eq!(options.target, Some(PathBuf::from("/tmp/site")));

        let input = args(&["--verbose", "pkg.whl", "--target=/tmp/other"]);
        let options = super::parse_install(&input, Verbosity::Normal).unwrap();
        assert_eq!(options.target, Some(PathBuf::from("/tmp/other")));
        assert!(options.verbosity.is_verbose());
    }

    #[test]
    fn install_requires_exactly_one_wheel() {
        let error = super::parse_install(&args(&[]), Verbosity::Normal).unwrap_err();
        assert_eq!(error.code, 2);
        assert!(error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("missing wheel file"));

        let error =
            super::parse_install(&args(&["a.whl", "b.whl"]), Verbosity::Normal).unwrap_err();
        assert_eq!(error.code, 2);
        assert!(error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("unexpected argument 'b.whl'"));
    }
}
