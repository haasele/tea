//! Tests for `tea completions` and the verbose `tea --version` output.
//!
//! The binary is driven through `CARGO_BIN_EXE_tea`, like the other CLI tests,
//! and only the standard library is used.

use std::process::{Command, Output};

/// Runs the `tea` binary and returns `(exit code, stdout, stderr)`.
fn run(args: &[&str]) -> (i32, String, String) {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_tea"))
        .args(args)
        .output()
        .expect("failed to spawn tea binary");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

const COMMANDS: &[&str] = &[
    "new",
    "init",
    "check",
    "run",
    "infuse",
    "steep",
    "brew",
    "flavors",
    "build",
    "test",
    "pytest",
    "fmt",
    "lint",
    "find",
    "clean",
    "doctor",
    "gc",
    "repl",
    "add",
    "remove",
    "sync",
    "lock",
    "update",
    "upgrade",
    "completions",
    "help",
];

const OPTIONS: &[&str] = &[
    "--json",
    "--color",
    "--no-color",
    "--verbose",
    "--quiet",
    "-o",
    "--output",
    "--runtime-lib",
    "--no-cache",
    "--flavor",
    "--merge",
    "--show",
    "--force",
    "--check",
    "--dry-run",
    "--no-sync",
    "--beta",
    "--no-echo",
    "--no-banner",
    "--no-ui",
    "--stats",
    "--use-hydro-semantics",
];

fn assert_script_complete(shell: &str, script: &str) {
    for &command in COMMANDS {
        assert!(
            script.contains(command),
            "{shell} completion is missing command '{command}'"
        );
    }
    for &option in OPTIONS {
        assert!(
            script.contains(option),
            "{shell} completion is missing option '{option}'"
        );
    }
}

#[test]
fn completions_bash_script() {
    let (code, stdout, stderr) = run(&["completions", "bash", "--print"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("complete -F _tea tea"), "stdout: {stdout}");
    assert!(stdout.contains("compgen"), "stdout: {stdout}");
    assert_script_complete("bash", &stdout);
}

#[test]
fn completions_zsh_script() {
    let (code, stdout, stderr) = run(&["completions", "zsh", "--print"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.starts_with("#compdef tea"), "stdout: {stdout}");
    assert!(stdout.contains("compdef _tea tea"), "stdout: {stdout}");
    assert_script_complete("zsh", &stdout);
}

#[test]
fn completions_fish_script() {
    let (code, stdout, stderr) = run(&["completions", "fish", "--print"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("complete -c tea"), "stdout: {stdout}");
    assert_script_complete("fish", &stdout);
}

#[test]
fn completions_unknown_shell_is_a_usage_error() {
    let (code, stdout, stderr) = run(&["completions", "powershell"]);
    assert_eq!(code, 2, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.is_empty(), "stdout: {stdout}");
    assert!(
        stderr.contains("unsupported shell 'powershell'"),
        "stderr: {stderr}"
    );
    for shell in ["bash", "zsh", "fish"] {
        assert!(stderr.contains(shell), "stderr: {stderr}");
    }
}

#[test]
fn completions_missing_shell_asks_for_one_without_the_overview() {
    let (code, stdout, stderr) = run(&["completions"]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stdout.is_empty(), "stdout: {stdout}");
    assert!(
        stderr.contains("please specify your shell (bash, zsh, fish)"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("tea completions <shell>"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("tea completions bash"), "stderr: {stderr}");
    assert!(!stderr.contains("Global options"), "stderr: {stderr}");
    assert!(!stderr.contains("Usage: tea <COMMAND>"), "stderr: {stderr}");
}

#[test]
fn completions_install_writes_files_under_home() {
    let home = std::env::temp_dir().join(format!("tea-completions-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tea"))
        .args(["completions", "zsh"])
        .env("HOME", &home)
        .env_remove("XDG_DATA_HOME")
        .env_remove("ZDOTDIR")
        .output()
        .expect("run tea");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(
        home.join(".local/share/tea/completions/_tea").is_file(),
        "script missing"
    );
    let rc = std::fs::read_to_string(home.join(".zshrc")).unwrap();
    assert!(rc.contains("tea completions"), "{rc}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn version_prints_one_line() {
    let (code, stdout, stderr) = run(&["--version"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        stdout,
        format!("tea {}\n", env!("CARGO_PKG_VERSION")),
        "unexpected version output"
    );
    assert_eq!(stdout.lines().count(), 1);

    let (code, stdout, _) = run(&["-V"]);
    assert_eq!(code, 0);
    assert_eq!(stdout.lines().count(), 1);
}

#[test]
fn version_verbose_reports_version_target_and_backend() {
    for args in [vec!["--version", "--verbose"], vec!["-V", "--verbose"]] {
        let (code, stdout, stderr) = run(&args);
        assert_eq!(code, 0, "stderr: {stderr}");
        let version_line = format!("tea {}", env!("CARGO_PKG_VERSION"));
        assert_eq!(stdout.lines().next(), Some(version_line.as_str()));
        assert!(
            stdout.contains(env!("CARGO_PKG_VERSION")),
            "stdout: {stdout}"
        );
        let target = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        assert!(stdout.contains(&target), "stdout: {stdout}");
        assert!(stdout.contains("Cranelift"), "stdout: {stdout}");
        assert!(stdout.contains("runtime: workspace"), "stdout: {stdout}");
        assert!(
            stdout.contains("python: 3.14.9 compatibility target (ABI cpython-314)"),
            "stdout: {stdout}"
        );
    }
}

#[test]
fn version_rejects_unknown_options() {
    let (code, _, stderr) = run(&["--version", "--nope"]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(
        stderr.contains("unexpected argument '--nope'"),
        "stderr: {stderr}"
    );
}
