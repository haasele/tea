//! Tests for `tea update`: the uv executable is a fake shell script, so no
//! real project is resolved.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::TestDir;

mod support;

fn output_parts(output: Output) -> (i32, String, String) {
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A shell script standing in for `uv`; it records its arguments and can copy
/// a prepared lockfile into the project.
struct FakeUv {
    program: PathBuf,
    log: PathBuf,
}

impl FakeUv {
    fn new(directory: &Path) -> FakeUv {
        let program = directory.join("fake-uv");
        let log = directory.join("uv.log");
        std::fs::write(
            &program,
            "#!/bin/sh\n\
             {\n\
               printf 'cwd=%s\\n' \"$(pwd -P)\"\n\
               for arg in \"$@\"; do\n\
                 printf 'arg=%s\\n' \"$arg\"\n\
               done\n\
             } >> \"$TEA_FAKE_UV_LOG\"\n\
             if [ \"${1:-}\" = \"lock\" ] && [ -n \"${TEA_FAKE_UV_LOCKFILE:-}\" ]; then\n\
               cp \"$TEA_FAKE_UV_LOCKFILE\" uv.lock\n\
             fi\n\
             exit \"${TEA_FAKE_UV_EXIT:-0}\"\n",
        )
        .expect("failed to write fake uv");
        support::make_executable(&program);
        FakeUv { program, log }
    }

    fn run(
        &self,
        directory: &Path,
        args: &[&str],
        lockfile: Option<&Path>,
        exit: &str,
    ) -> (i32, String, String, Vec<String>) {
        let _ = std::fs::remove_file(&self.log);
        let mut command = Command::new(env!("CARGO_BIN_EXE_tea"));
        command
            .args(args)
            .current_dir(directory)
            .env("TEA_UV", &self.program)
            .env("TEA_FAKE_UV_LOG", &self.log)
            .env("TEA_FAKE_UV_EXIT", exit);
        if let Some(lockfile) = lockfile {
            command.env("TEA_FAKE_UV_LOCKFILE", lockfile);
        }
        let (code, stdout, stderr) = output_parts(command.output().expect("failed to spawn tea"));
        let recorded = std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        (code, stdout, stderr, recorded)
    }
}

fn lock(packages: &[(&str, &str)]) -> String {
    let mut text = String::from("version = 1\n");
    for (name, version) in packages {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        ));
    }
    text
}

fn project(directory: &TestDir) {
    directory.write("pyproject.toml", "[project]\nname = \"demo\"\n");
}

fn canonical(directory: &Path) -> String {
    format!(
        "cwd={}",
        directory
            .canonicalize()
            .expect("canonical temp dir")
            .display()
    )
}

#[test]
fn updates_all_dependencies_and_syncs() {
    let directory = TestDir::new("update-all");
    project(&directory);
    directory.write("uv.lock", &lock(&[("foo", "1.0.0"), ("bar", "0.5.0")]));
    let new_lock = directory.join("new.lock");
    std::fs::write(
        &new_lock,
        lock(&[("foo", "1.2.0"), ("bar", "0.5.0"), ("baz", "2.0.0")]),
    )
    .expect("new lock");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) =
        fake.run(directory.path(), &["update"], Some(&new_lock), "0");
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Updated foo 1.0.0 -> 1.2.0"), "{stdout}");
    assert!(stdout.contains("Added baz 2.0.0"), "{stdout}");
    assert!(
        !stdout.contains("bar"),
        "unchanged packages are not reported: {stdout}"
    );
    assert_eq!(
        recorded,
        vec![
            canonical(directory.path()),
            String::from("arg=lock"),
            String::from("arg=--upgrade"),
            canonical(directory.path()),
            String::from("arg=sync"),
        ]
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("uv.lock")).expect("lockfile"),
        std::fs::read_to_string(&new_lock).expect("new lock")
    );
}

#[test]
fn named_packages_upgrade_only_those() {
    let directory = TestDir::new("update-named");
    project(&directory);
    directory.write("uv.lock", &lock(&[("foo", "1.0.0"), ("bar", "1.0.0")]));
    let new_lock = directory.join("new.lock");
    std::fs::write(&new_lock, lock(&[("foo", "1.1.0"), ("bar", "1.2.0")])).expect("new lock");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) = fake.run(
        directory.path(),
        &["update", "foo", "bar"],
        Some(&new_lock),
        "0",
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(
        recorded,
        vec![
            canonical(directory.path()),
            String::from("arg=lock"),
            String::from("arg=--upgrade-package"),
            String::from("arg=foo"),
            String::from("arg=--upgrade-package"),
            String::from("arg=bar"),
            canonical(directory.path()),
            String::from("arg=sync"),
        ]
    );
    assert!(
        !recorded.iter().any(|line| line == "arg=--upgrade"),
        "named packages must not upgrade everything: {recorded:?}"
    );
}

#[test]
fn no_sync_stops_after_the_lockfile() {
    let directory = TestDir::new("update-no-sync");
    project(&directory);
    directory.write("uv.lock", &lock(&[("foo", "1.0.0")]));
    let new_lock = directory.join("new.lock");
    std::fs::write(&new_lock, lock(&[("foo", "1.1.0")])).expect("new lock");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) = fake.run(
        directory.path(),
        &["update", "--no-sync"],
        Some(&new_lock),
        "0",
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Updated foo 1.0.0 -> 1.1.0"), "{stdout}");
    assert!(
        !recorded.iter().any(|line| line == "arg=sync"),
        "--no-sync must not run uv sync: {recorded:?}"
    );
}

#[test]
fn dry_run_restores_the_lockfile() {
    let directory = TestDir::new("update-dry-run");
    project(&directory);
    let old = lock(&[("foo", "1.0.0")]);
    directory.write("uv.lock", &old);
    let new_lock = directory.join("new.lock");
    std::fs::write(&new_lock, lock(&[("foo", "9.9.9")])).expect("new lock");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) = fake.run(
        directory.path(),
        &["update", "--dry-run"],
        Some(&new_lock),
        "0",
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Updated foo 1.0.0 -> 9.9.9"), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(directory.join("uv.lock")).expect("lockfile"),
        old,
        "--dry-run must restore the previous lockfile"
    );
    assert!(
        !recorded.iter().any(|line| line == "arg=sync"),
        "--dry-run must not sync: {recorded:?}"
    );
}

#[test]
fn missing_project_is_a_setup_error() {
    let directory = TestDir::new("update-no-project");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) = fake.run(directory.path(), &["update"], None, "0");
    assert_eq!(code, 2, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("no project"), "{stderr}");
    assert!(recorded.is_empty(), "uv must not run without a project");
}

#[test]
fn project_is_found_from_a_subdirectory() {
    let directory = TestDir::new("update-subdir");
    project(&directory);
    directory.write("uv.lock", &lock(&[("foo", "1.0.0")]));
    std::fs::create_dir_all(directory.join("nested/deeper")).expect("nested dir");
    let new_lock = directory.join("new.lock");
    std::fs::write(&new_lock, lock(&[("foo", "1.1.0")])).expect("new lock");
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, recorded) = fake.run(
        &directory.join("nested/deeper"),
        &["update"],
        Some(&new_lock),
        "0",
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(recorded.first(), Some(&canonical(directory.path())));
    assert_eq!(
        std::fs::read_to_string(directory.join("uv.lock")).expect("lockfile"),
        std::fs::read_to_string(&new_lock).expect("new lock")
    );
}

#[test]
fn uv_failure_is_propagated() {
    let directory = TestDir::new("update-failure");
    project(&directory);
    let old = lock(&[("foo", "1.0.0")]);
    directory.write("uv.lock", &old);
    let fake = FakeUv::new(directory.path());

    let (code, stdout, stderr, _recorded) = fake.run(directory.path(), &["update"], None, "7");
    assert_eq!(code, 7, "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(
        std::fs::read_to_string(directory.join("uv.lock")).expect("lockfile"),
        old
    );
}

#[test]
fn finds_uv_on_path() {
    let directory = TestDir::new("update-path");
    project(&directory);
    let bin = directory.join("bin");
    std::fs::create_dir_all(&bin).expect("bin directory");
    let log = directory.join("path-uv.log");
    let program = bin.join("uv");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nexit 0\n",
            log.display()
        ),
    )
    .expect("fake uv on PATH");
    support::make_executable(&program);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let output = Command::new(env!("CARGO_BIN_EXE_tea"))
        .args(["update", "--no-sync"])
        .current_dir(directory.path())
        .env("PATH", path)
        .env_remove("TEA_UV")
        .output()
        .expect("failed to spawn tea");
    let (code, stdout, stderr) = output_parts(output);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    let recorded = std::fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(
        recorded.lines().collect::<Vec<_>>(),
        ["lock", "--upgrade"],
        "uv must be found on PATH when TEA_UV is unset"
    );
}

#[test]
fn rejects_unknown_options() {
    let directory = TestDir::new("update-bad-option");
    project(&directory);
    let fake = FakeUv::new(directory.path());

    let (code, _stdout, stderr, _recorded) =
        fake.run(directory.path(), &["update", "--bogus"], None, "0");
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("unsupported option '--bogus'"), "{stderr}");
}
