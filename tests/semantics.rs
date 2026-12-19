//! End-to-end coverage for Tea's integration of Hydro semantics.
//!
//! The built binary is driven through `CARGO_BIN_EXE_tea`; only the standard
//! library is used.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> TestDir {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tea-semantics-{}-{name}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        TestDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.path.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&path, source).expect("write source");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn parts(output: Output) -> (i32, String, String) {
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn run_in(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_tea"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("spawn tea");
    parts(output)
}

fn run_in_with_env(dir: &Path, args: &[&str], envs: &[(&str, &OsStr)]) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tea"));
    command.args(args).current_dir(dir);
    for (key, value) in envs {
        command.env(key, value);
    }
    parts(command.output().expect("spawn tea"))
}

fn runtime_lib_present() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    exe.ancestors()
        .any(|dir| dir.join("libhydro_runtime.a").is_file())
}

#[test]
fn init_scaffold_is_accepted_by_check_and_runs_with_infuse() {
    let dir = TestDir::new("init-scaffold");
    let (code, stdout, stderr) = run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]);
    assert_eq!(code, 0, "init failed:\n{stdout}\n{stderr}");
    assert!(
        stdout.contains("composables/greeting.hy") || stdout.contains("composables\\greeting.hy"),
        "init must print created files:\n{stdout}"
    );
    assert!(dir.path().join("demo/hydro.toml").is_file());
    assert!(dir.path().join("demo/executors/main.hy").is_file());

    let entry = dir.path().join("demo/executors/main.hy");
    let entry = entry.to_str().expect("UTF-8 path");
    let (code, _stdout, stderr) = run_in(dir.path(), &["check", "--use-hydro-semantics", entry]);
    assert_eq!(code, 0, "check failed:\n{stderr}");

    let (code, stdout, stderr) = run_in(dir.path(), &["infuse", "--use-hydro-semantics", entry]);
    assert_eq!(code, 0, "infuse failed:\n{stderr}");
    assert_eq!(stdout, "Hello, Hydro!\n");
}

#[test]
fn init_refuses_to_overwrite_existing_files() {
    let dir = TestDir::new("init-overwrite");
    assert_eq!(
        run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]).0,
        0
    );
    let entry = dir.path().join("demo/executors/main.hy");
    let before = std::fs::read_to_string(&entry).expect("read entry");

    let (code, _stdout, stderr) = run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]);
    assert_ne!(code, 0, "a second init must fail");
    assert!(
        stderr.contains("refusing to overwrite"),
        "missing overwrite diagnostic:\n{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(&entry).expect("read entry"),
        before,
        "the existing entry must not change"
    );
}

#[test]
fn layer_violation_reports_file_line_and_exit_code() {
    let dir = TestDir::new("layer-violation");
    assert_eq!(
        run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]).0,
        0
    );
    let entry = dir.path().join("demo/executors/main.hy");
    std::fs::write(
        &entry,
        "def wrong_layer():\n    return 1\n\nprint(wrong_layer())\n",
    )
    .expect("write violation");

    let (code, _stdout, stderr) = run_in(
        dir.path(),
        &[
            "check",
            "--use-hydro-semantics",
            entry.to_str().expect("UTF-8 path"),
        ],
    );
    assert_eq!(code, 1, "a layer violation must fail:\n{stderr}");
    assert!(stderr.contains("HYD0402"), "missing HYD0402:\n{stderr}");
    assert!(
        stderr.contains("main.hy:1:"),
        "diagnostic must name file:line:\n{stderr}"
    );
}

#[test]
fn default_mode_keeps_ordinary_python_behaviour() {
    let dir = TestDir::new("default-mode");
    let program = dir.write(
        "plain.py",
        "def ordinary():\n    return 7\n\nprint(ordinary())\n",
    );
    let (code, stdout, stderr) = run_in(
        dir.path(),
        &["check", program.to_str().expect("UTF-8 path")],
    );
    assert_eq!(code, 0, "default check changed:\n{stderr}");
    assert!(stdout.is_empty());

    let (code, stdout, stderr) = run_in(
        dir.path(),
        &["infuse", program.to_str().expect("UTF-8 path")],
    );
    assert_eq!(code, 0, "default infuse changed:\n{stderr}");
    assert_eq!(stdout, "7\n");
}

#[test]
fn hydro_toml_activates_the_mode_without_the_flag() {
    let dir = TestDir::new("toml-activation");
    assert_eq!(
        run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]).0,
        0
    );
    let entry = dir.path().join("demo/executors/main.hy");
    let (code, stdout, stderr) =
        run_in(dir.path(), &["infuse", entry.to_str().expect("UTF-8 path")]);
    assert_eq!(code, 0, "hydro.toml activation failed:\n{stderr}");
    assert_eq!(stdout, "Hello, Hydro!\n");
}

#[test]
fn run_without_the_flag_still_delegates_to_uv() {
    let dir = TestDir::new("run-uv");
    let log = dir.path().join("uv.log");
    let fake = dir.path().join("fake-uv");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$TEA_FAKE_UV_LOG\"\nexit 0\n",
    )
    .expect("write fake uv");
    let mut permissions = std::fs::metadata(&fake).expect("stat").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&fake, permissions).expect("chmod");

    let program = dir.write("app.py", "this is not python\n");
    let (code, _stdout, stderr) = run_in_with_env(
        dir.path(),
        &["run", program.to_str().expect("UTF-8 path")],
        &[
            ("TEA_UV", fake.as_os_str()),
            ("TEA_FAKE_UV_LOG", log.as_os_str()),
        ],
    );
    assert_eq!(code, 0, "uv routing failed:\n{stderr}");
    let recorded = std::fs::read_to_string(&log).expect("uv log");
    assert!(recorded.contains("app.py"), "uv did not receive the file");
    assert!(!recorded.contains("--use-hydro-semantics"));
}

#[test]
fn run_with_the_flag_uses_hydro_and_does_not_call_uv() {
    let dir = TestDir::new("run-hydro");
    let log = dir.path().join("uv.log");
    let fake = dir.path().join("fake-uv");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf 'called\\n' >> \"$TEA_FAKE_UV_LOG\"\nexit 0\n",
    )
    .expect("write fake uv");
    let mut permissions = std::fs::metadata(&fake).expect("stat").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&fake, permissions).expect("chmod");

    let program = dir.write("app.py", "print(\"hydro run\")\n");
    let (code, stdout, stderr) = run_in_with_env(
        dir.path(),
        &[
            "run",
            "--use-hydro-semantics",
            program.to_str().expect("UTF-8 path"),
        ],
        &[
            ("TEA_UV", fake.as_os_str()),
            ("TEA_FAKE_UV_LOG", log.as_os_str()),
        ],
    );
    assert_eq!(code, 0, "Hydro run failed:\n{stderr}");
    assert_eq!(stdout, "hydro run\n");
    assert!(!log.exists(), "the Hydro path must not invoke uv");
}

#[test]
fn flag_is_not_forwarded_to_the_program() {
    let dir = TestDir::new("not-forwarded");
    let program = dir.write(
        "args.py",
        "import sys\nprint(len(sys.argv))\nprint(sys.argv[1])\n",
    );
    let (code, stdout, stderr) = run_in(
        dir.path(),
        &[
            "infuse",
            "--use-hydro-semantics",
            program.to_str().expect("UTF-8 path"),
            "--use-hydro-semantics",
        ],
    );
    assert_eq!(code, 0, "infuse failed:\n{stderr}");
    assert_eq!(
        stdout, "2\n--use-hydro-semantics\n",
        "the flag before the file is consumed; later tokens belong to the program"
    );
}

#[test]
fn fmt_and_lint_reject_the_flag() {
    let dir = TestDir::new("reject-flag");
    let program = dir.write("app.py", "print(1)\n");
    let path = program.to_str().expect("UTF-8 path");
    for command in ["fmt", "lint"] {
        let (code, _stdout, stderr) = run_in(dir.path(), &[command, "--use-hydro-semantics", path]);
        assert_eq!(code, 2, "{command} must reject the flag");
        assert!(
            stderr.contains("'--use-hydro-semantics' is not supported"),
            "missing clear error for {command}:\n{stderr}"
        );
    }
}

#[test]
fn uv_passthrough_commands_reject_the_flag() {
    let dir = TestDir::new("reject-uv");
    let log = dir.path().join("uv.log");
    let fake = dir.path().join("fake-uv");
    std::fs::write(&fake, "#!/bin/sh\nexit 0\n").expect("write fake uv");
    let mut permissions = std::fs::metadata(&fake).expect("stat").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&fake, permissions).expect("chmod");

    let (code, _stdout, stderr) = run_in_with_env(
        dir.path(),
        &["add", "--use-hydro-semantics", "requests"],
        &[
            ("TEA_UV", fake.as_os_str()),
            ("TEA_FAKE_UV_LOG", log.as_os_str()),
        ],
    );
    assert_eq!(code, 2);
    assert!(
        stderr.contains("'--use-hydro-semantics' is not supported"),
        "missing clear error:\n{stderr}"
    );
}

#[test]
fn steep_keeps_profiles_separate_per_mode() {
    let dir = TestDir::new("flavor-modes");
    let program = dir.write(
        "hot.py",
        "def hot():\n    return 1\n\nhot()\nprint(\"ok\")\n",
    );
    let path = program.to_str().expect("UTF-8 path");

    assert_eq!(
        run_in(dir.path(), &["steep", "--flavor", "shared", path]).0,
        0
    );
    assert_eq!(
        run_in(
            dir.path(),
            &["steep", "--use-hydro-semantics", "--flavor", "shared", path]
        )
        .0,
        0
    );

    let python = std::fs::read_to_string(dir.path().join(".tea/flavors/shared.json"))
        .expect("python flavor");
    let hydro = std::fs::read_to_string(dir.path().join(".tea/flavors/hydro/shared.json"))
        .expect("hydro flavor");
    assert!(python.contains("\"runs\":1"), "{python}");
    assert!(hydro.contains("\"runs\":1"), "{hydro}");
}

#[test]
fn project_build_and_brew_produce_runnable_binaries() {
    if !runtime_lib_present() {
        eprintln!("skipping project_build_and_brew: libhydro_runtime.a not found");
        return;
    }
    let dir = TestDir::new("project-build");
    assert_eq!(
        run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]).0,
        0
    );
    let project = dir.path().join("demo");
    let binary = dir.path().join("app");
    let (code, _stdout, stderr) = run_in(
        &project,
        &[
            "build",
            "--use-hydro-semantics",
            "-o",
            binary.to_str().expect("UTF-8 path"),
        ],
    );
    assert_eq!(code, 0, "project build failed:\n{stderr}");
    let output = Command::new(&binary).output().expect("run project binary");
    let (code, stdout, stderr) = parts(output);
    assert_eq!(code, 0, "project binary failed:\n{stderr}");
    assert_eq!(stdout, "Hello, Hydro!\n");

    let brewed = dir.path().join("brewed");
    let (code, _stdout, stderr) = run_in(
        &project,
        &[
            "brew",
            "--use-hydro-semantics",
            "-o",
            brewed.to_str().expect("UTF-8 path"),
        ],
    );
    assert_eq!(code, 0, "project brew failed:\n{stderr}");
    let output = Command::new(&brewed).output().expect("run brewed binary");
    let (code, stdout, _stderr) = parts(output);
    assert_eq!(code, 0);
    assert_eq!(stdout, "Hello, Hydro!\n");
}

#[test]
fn a_cached_aot_artifact_from_the_wrong_mode_is_rejected() {
    if !runtime_lib_present() {
        eprintln!(
            "skipping a_cached_aot_artifact_from_the_wrong_mode: libhydro_runtime.a not found"
        );
        return;
    }
    let dir = TestDir::new("artifact-mismatch");
    let program = dir.write("app.py", "print(\"mode\")\n");
    let path = program.to_str().expect("UTF-8 path");
    let python = dir.path().join("python-bin");
    let hydro = dir.path().join("hydro-bin");
    let python_arg = python.to_str().expect("UTF-8 path");
    let hydro_arg = hydro.to_str().expect("UTF-8 path");

    let (code, _stdout, stderr) = run_in(dir.path(), &["build", path, "-o", python_arg]);
    assert_eq!(code, 0, "default build failed:\n{stderr}");
    let (code, _stdout, stderr) = run_in(
        dir.path(),
        &["build", "--use-hydro-semantics", path, "-o", hydro_arg],
    );
    assert_eq!(code, 0, "Hydro build failed:\n{stderr}");

    // Find the two cached objects: the Hydro one carries the metadata marker.
    let cache = dir.path().join(".tea/cache");
    let mut objects: Vec<PathBuf> = std::fs::read_dir(&cache)
        .expect("cache directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "o"))
        .collect();
    objects.sort();
    assert_eq!(objects.len(), 2, "expected one cached object per mode");
    let (hydro_object, python_object) = objects
        .iter()
        .find_map(|path| {
            let bytes = std::fs::read(path).ok()?;
            (hydro_codegen::aot_artifact_semantics(&bytes)
                == Some(hydro_ir::SemanticsMode::HydroNative))
            .then(|| {
                (
                    path.clone(),
                    objects.iter().find(|other| *other != path).cloned(),
                )
            })
        })
        .expect("Hydro marker in a cached object");
    let python_object = python_object.expect("Python cache key");
    std::fs::copy(&hydro_object, &python_object).expect("inject mismatching object");

    let (code, _stdout, stderr) = run_in(dir.path(), &["build", path, "-o", python_arg]);
    assert_eq!(
        code, 1,
        "the mismatching artifact must be an error:\n{stderr}"
    );
    assert!(stderr.contains("HYD0407"), "missing HYD0407:\n{stderr}");
    assert!(
        stderr.contains("rebuild the artifact"),
        "missing actionable rebuild hint:\n{stderr}"
    );
}

#[test]
fn help_documents_the_semantics_flag_for_supported_commands() {
    let dir = TestDir::new("help");
    for command in [
        "run", "infuse", "steep", "brew", "build", "check", "test", "pytest", "repl", "init", "new",
    ] {
        let (code, stdout, stderr) = run_in(dir.path(), &["help", command]);
        assert_eq!(code, 0, "help {command} failed:\n{stderr}");
        assert!(
            stdout.contains("--use-hydro-semantics"),
            "help {command} does not document the flag:\n{stdout}"
        );
    }
}

/// `[targets.NAME]`, the default entry and the generated `pyproject.toml`.
#[test]
fn named_targets_and_default_entry() {
    let dir = TestDir::new("targets");
    let (code, _out, err) = run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]);
    assert_eq!(code, 0, "init failed:\n{err}");
    let project = dir.path().join("demo");
    let pyproject =
        std::fs::read_to_string(project.join("pyproject.toml")).expect("pyproject.toml");
    assert!(pyproject.contains("name = \"demo\""), "{pyproject}");

    let toml_path = project.join("hydro.toml");
    let mut toml = std::fs::read_to_string(&toml_path).expect("hydro.toml");
    toml.push_str(
        "\n[targets.dev]\nmode = \"infuse\"\n\n[targets.release]\nmode = \"brew\"\noutput = \"dist/app\"\n",
    );
    std::fs::write(&toml_path, toml).expect("write hydro.toml");

    // Without a source, `infuse` and `run` use `[app] entry`; a target name works too.
    for args in [
        &["infuse"][..],
        &["infuse", "dev"],
        &["run"],
        &["run", "dev"],
    ] {
        let (code, stdout, stderr) = run_in(&project, args);
        assert_eq!(code, 0, "{args:?} failed:\n{stderr}");
        assert_eq!(stdout, "Hello, Hydro!\n", "{args:?}");
    }

    // A target runs only with its own mode.
    let (code, _out, err) = run_in(&project, &["infuse", "release"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("brew target"), "{err}");
    let (code, _out, err) = run_in(&project, &["brew", "dev"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("infuse target"), "{err}");

    // A bad table is a configuration error.
    std::fs::write(
        &toml_path,
        std::fs::read_to_string(&toml_path).unwrap() + "\n[targets.dev]\n",
    )
    .unwrap();
    let (code, _out, err) = run_in(&project, &["infuse", "dev"]);
    assert_ne!(code, 0);
    assert!(err.contains("duplicate target"), "{err}");
}

#[test]
fn brew_target_builds_to_its_output() {
    if !runtime_lib_present() {
        return;
    }
    let dir = TestDir::new("brew-target");
    let (code, _out, err) = run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]);
    assert_eq!(code, 0, "{err}");
    let project = dir.path().join("demo");
    let toml_path = project.join("hydro.toml");
    let toml = std::fs::read_to_string(&toml_path).unwrap()
        + "\n[targets.release]\nmode = \"brew\"\noutput = \"dist/app\"\n";
    std::fs::write(&toml_path, toml).unwrap();
    std::fs::create_dir_all(project.join("dist")).unwrap();
    let (code, _out, err) = run_in(&project, &["brew", "release"]);
    assert_eq!(code, 0, "brew failed:\n{err}");
    assert!(project.join("dist/app").is_file());
}

#[test]
fn hy_scaffold_runs_from_a_relative_path_and_fmt_normalises_run() {
    let dir = TestDir::new("hy-relative");
    assert_eq!(
        run_in(dir.path(), &["init", "--use-hydro-semantics", "demo"]).0,
        0
    );
    let project = dir.path().join("demo");
    assert!(project.join("composables/greeting.hy").is_file());
    assert!(
        !project.join("composables/greeting.py").exists(),
        "the scaffold must use .hy"
    );

    let (code, stdout, stderr) = run_in(&project, &["infuse", "executors/main.hy"]);
    assert_eq!(code, 0, "relative infuse failed:\n{stderr}");
    assert_eq!(stdout, "Hello, Hydro!\n");

    let entry = project.join("executors/main.hy");
    let mut source = std::fs::read_to_string(&entry).expect("read entry");
    source.push_str("x = run   greeting.greeting(\"a\")  \n");
    std::fs::write(&entry, source).expect("write entry");
    let (code, _out, _err) = run_in(&project, &["fmt", "--check", "executors/main.hy"]);
    assert_eq!(code, 1, "fmt --check must flag the unformatted run");
    let (code, _out, err) = run_in(&project, &["fmt", "executors/main.hy"]);
    assert_eq!(code, 0, "fmt failed:\n{err}");
    let formatted = std::fs::read_to_string(&entry).expect("read entry");
    assert!(
        formatted.ends_with("x = run greeting.greeting(\"a\")\n"),
        "{formatted}"
    );
}

#[test]
fn init_and_new_default_to_the_hydro_semantics_layout() {
    let dir = TestDir::new("init-default");
    let (code, _out, err) = run_in(dir.path(), &["init", "demo"]);
    assert_eq!(code, 0, "init failed:\n{err}");
    let demo = dir.path().join("demo");
    for path in [
        "hydro.toml",
        "composables/greeting.hy",
        "executors/main.hy",
        "models/classes/.gitkeep",
        "api/.gitkeep",
        "connectors/.gitkeep",
        "pyproject.toml",
    ] {
        assert!(demo.join(path).exists(), "missing {path}");
    }
    assert!(!demo.join("main.py").exists());
    let toml = std::fs::read_to_string(demo.join("hydro.toml")).expect("hydro.toml");
    assert!(toml.contains("semantics = \"hydro\""), "{toml}");

    let (code, _out, err) = run_in(dir.path(), &["new", "other"]);
    assert_eq!(code, 0, "new failed:\n{err}");
    assert!(dir.path().join("other/executors/main.hy").is_file());

    let (code, _out, err) = run_in(dir.path(), &["new", "--plain", "flat"]);
    assert_eq!(code, 0, "new --plain failed:\n{err}");
    assert!(dir.path().join("flat/main.py").is_file());
    assert!(!dir.path().join("flat/hydro.toml").exists());
}
