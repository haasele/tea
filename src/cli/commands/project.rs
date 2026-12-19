//! `tea new` and `tea init`: create a minimal Hydro project scaffold.
//!
//! Overwrite policy: without `--force`, any destination that already exists and
//! is non-empty is a conflict and nothing is written. Missing or empty files
//! are always (re)created. With `--force`, existing files are overwritten.
//! A directory at any scaffold path is always an error.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::args::{parse_project, ProjectOptions, Verbosity};
use crate::cli::{diag, CliError, CliResult};

const MAIN_PY: &str = "print(\"Hello, Hydro!\")\n";
const GITIGNORE: &str = ".tea/\n__pycache__/\n";

pub(crate) fn cmd_new(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let options = parse_project(args, "new", true, verbosity)?;
    if options.use_hydro_semantics {
        return init_hydro(&options);
    }
    if options.path.exists() {
        if !options.path.is_dir() {
            return Err(CliError::new(
                1,
                format!(
                    "tea: new: '{}' already exists and is not a directory",
                    options.path.display()
                ),
            ));
        }
        if !options.force {
            return Err(CliError::new(
                1,
                format!(
                    "tea: new: directory '{}' already exists \
                     (use --force to scaffold into it)",
                    options.path.display()
                ),
            ));
        }
    }
    fs::create_dir_all(&options.path).map_err(|error| {
        CliError::new(
            1,
            format!(
                "tea: new: cannot create directory '{}': {error}",
                options.path.display()
            ),
        )
    })?;
    scaffold(&options.path, options.force, options.verbosity)
}

pub(crate) fn cmd_init(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let options: ProjectOptions = parse_project(args, "init", false, verbosity)?;
    if options.use_hydro_semantics {
        return init_hydro(&options);
    }
    if !options.path.is_dir() {
        return Err(CliError::new(
            1,
            format!(
                "tea: init: '{}' is not an existing directory",
                options.path.display()
            ),
        ));
    }
    scaffold(&options.path, options.force, options.verbosity)
}

/// `tea init/new` (default; `--plain` opts out): write the Hydro project layout via
/// the frontend's `init_project`, which refuses to overwrite existing files.
fn init_hydro(options: &ProjectOptions) -> CliResult {
    let name = project_name(&options.path);
    let files = hydro_frontend::init_project(&options.path, &name).map_err(|diagnostics| {
        let diagnostic_options = diag::Options {
            verbosity: options.verbosity,
            ..diag::Options::default()
        };
        let code = diag::report(
            &diagnostics,
            None,
            &options.path,
            "create the project",
            &diagnostic_options,
        );
        CliError::silent(code)
    })?;
    // `uv sync`/`tea sync`/`tea add` need a pyproject.toml; never overwrite one.
    let pyproject_path = options.path.join("pyproject.toml");
    let mut files = files;
    if !pyproject_path.exists() {
        fs::write(&pyproject_path, pyproject(&name)).map_err(|error| {
            CliError::new(
                2,
                format!("tea: cannot write '{}': {error}", pyproject_path.display()),
            )
        })?;
        files.push(pyproject_path);
    }
    if !options.verbosity.is_quiet() {
        for file in files {
            println!("created {}", file.display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn scaffold(directory: &Path, force: bool, verbosity: Verbosity) -> CliResult {
    let name = project_name(directory);
    let files = [
        ("main.py", MAIN_PY.to_string()),
        ("pyproject.toml", pyproject(&name)),
        (".gitignore", GITIGNORE.to_string()),
    ];

    // Check every destination first so a refusal leaves the directory untouched.
    let mut conflicts = Vec::new();
    for (file, _) in &files {
        let path = directory.join(file);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => conflicts.push(path),
            Ok(metadata) if !force && metadata.len() > 0 => conflicts.push(path),
            _ => {}
        }
    }
    if !conflicts.is_empty() {
        let mut list = String::new();
        for (index, path) in conflicts.iter().enumerate() {
            if index > 0 {
                list.push_str(", ");
            }
            list.push_str(&path.display().to_string());
        }
        return Err(CliError::new(
            1,
            format!(
                "tea: refusing to overwrite existing file(s): {list} \
                 (use --force to overwrite)"
            ),
        ));
    }

    for (file, contents) in &files {
        let path = directory.join(file);
        fs::write(&path, contents).map_err(|error| {
            CliError::new(
                1,
                format!("tea: cannot write '{}': {error}", path.display()),
            )
        })?;
        if !verbosity.is_quiet() {
            println!("created {}", path.display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Derives a PEP 503-style project name from the directory name.
fn project_name(directory: &Path) -> String {
    let raw = directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .or_else(|| {
            fs::canonicalize(directory).ok().and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
        })
        .unwrap_or_default();

    // Collapse every run of non-alphanumeric characters into one dash.
    let mut clean = String::new();
    let mut separated = false;
    for character in raw.chars() {
        if character.is_ascii_alphanumeric() {
            if separated && !clean.is_empty() {
                clean.push('-');
            }
            clean.push(character.to_ascii_lowercase());
            separated = false;
        } else {
            separated = true;
        }
    }
    while clean.ends_with('-') {
        clean.pop();
    }
    if clean.is_empty() {
        String::from("tea-project")
    } else {
        clean
    }
}

fn pyproject(name: &str) -> String {
    format!("[project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\n")
}
