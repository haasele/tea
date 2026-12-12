//! Offline tests for `install.sh`: the release API and tarballs come from a
//! local HTTP server, and the install directory is a temporary HOME.

mod support;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::{
    latest_release, publish_release, publish_release_with_bad_checksum, release_list,
    repository_root, ReleaseSpec, TestDir, TestServer,
};

fn output_parts(output: Output) -> (i32, String, String) {
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn install_script() -> PathBuf {
    repository_root().join("install.sh")
}

fn run_install(
    home: &Path,
    server_url: &str,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> (i32, String, String) {
    let mut command = Command::new("sh");
    command
        .arg(install_script())
        .args(args)
        .env("HOME", home)
        .env("TEA_INSTALL_DIR", home.join(".local/bin"))
        .env("TEA_UPDATE_API_URL", server_url)
        .env("NO_PROXY", "*")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy");
    for (key, value) in extra_env {
        command.env(key, value);
    }
    output_parts(command.output().expect("failed to run install.sh"))
}

fn home(directory: &TestDir) -> PathBuf {
    let home = directory.join("home");
    std::fs::create_dir_all(&home).expect("home directory");
    home
}

fn installed_version(home: &Path) -> String {
    let binary = home.join(".local/bin/tea");
    let output = Command::new(&binary)
        .output()
        .expect("failed to run the installed tea");
    assert!(
        output.status.success(),
        "installed tea failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn installs_the_latest_stable_release() {
    let server = TestServer::start();
    let releases = [ReleaseSpec::stable("v0.4.0")];
    publish_release(&server, "v0.4.0", "0.4.0", "abc1234");
    server.route(
        "/releases",
        "application/json",
        release_list(&server, &releases).into_bytes(),
    );
    server.route(
        "/releases/latest",
        "application/json",
        latest_release(&server, &releases[0]).into_bytes(),
    );

    let directory = TestDir::new("install-stable");
    let home = home(&directory);
    let (code, stdout, stderr) = run_install(&home, &server.url("/releases"), &[], &[]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Installed tea 0.4.0"), "{stdout}");
    assert!(stdout.contains("Hydro commit: abc1234"), "{stdout}");
    assert!(stdout.contains("PATH"), "missing PATH hint: {stdout}");
    assert_eq!(installed_version(&home), "tea 0.4.0\n");

    // Re-running is an upgrade, not an error.
    let (code, stdout, stderr) = run_install(&home, &server.url("/releases"), &[], &[]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(installed_version(&home), "tea 0.4.0\n");
}

#[test]
fn beta_installs_the_newest_prerelease() {
    let server = TestServer::start();
    let releases = [
        ReleaseSpec::stable("v0.4.0"),
        ReleaseSpec::beta("v0.5.0-beta.1"),
    ];
    publish_release(&server, "v0.4.0", "0.4.0", "stable123");
    publish_release(&server, "v0.5.0-beta.1", "0.5.0-beta.1", "beta123");
    server.route(
        "/releases",
        "application/json",
        release_list(&server, &releases).into_bytes(),
    );
    server.route(
        "/releases/latest",
        "application/json",
        latest_release(&server, &releases[0]).into_bytes(),
    );

    let directory = TestDir::new("install-beta");
    let home = home(&directory);
    let (code, stdout, stderr) = run_install(&home, &server.url("/releases"), &["--beta"], &[]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Installed tea 0.5.0-beta.1"), "{stdout}");
    assert_eq!(installed_version(&home), "tea 0.5.0-beta.1\n");
}

#[test]
fn version_pins_a_release_without_the_list_endpoint() {
    let server = TestServer::start();
    publish_release(&server, "v0.4.0", "0.4.0", "pinned123");

    let directory = TestDir::new("install-pin");
    let home = home(&directory);
    let (code, stdout, stderr) = run_install(
        &home,
        &server.url("/releases"),
        &["--version", "0.4.0"],
        &[],
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Installed tea 0.4.0"), "{stdout}");
    assert_eq!(installed_version(&home), "tea 0.4.0\n");
}

#[test]
fn checksum_mismatch_fails() {
    let server = TestServer::start();
    let releases = [ReleaseSpec::stable("v0.4.0")];
    publish_release_with_bad_checksum(&server, "v0.4.0", "0.4.0", "abc1234");
    server.route(
        "/releases/latest",
        "application/json",
        latest_release(&server, &releases[0]).into_bytes(),
    );

    let directory = TestDir::new("install-checksum");
    let home = home(&directory);
    let (code, stdout, stderr) = run_install(&home, &server.url("/releases"), &[], &[]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("checksum mismatch"), "{stderr}");
    assert!(!home.join(".local/bin/tea").exists());
}

#[test]
fn uninstall_removes_the_binary() {
    let server = TestServer::start();
    let releases = [ReleaseSpec::stable("v0.4.0")];
    publish_release(&server, "v0.4.0", "0.4.0", "abc1234");
    server.route(
        "/releases/latest",
        "application/json",
        latest_release(&server, &releases[0]).into_bytes(),
    );

    let directory = TestDir::new("install-uninstall");
    let home = home(&directory);
    assert_eq!(run_install(&home, &server.url("/releases"), &[], &[]).0, 0);
    let binary = home.join(".local/bin/tea");
    assert!(binary.exists());

    let (code, stdout, stderr) =
        run_install(&home, &server.url("/releases"), &["--uninstall"], &[]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Removed"), "{stdout}");
    assert!(!binary.exists());
}

#[test]
fn unsupported_platform_is_rejected() {
    let directory = TestDir::new("install-platform");
    let home = home(&directory);
    let bin = directory.join("bin");
    std::fs::create_dir_all(&bin).expect("fake bin");
    let uname = bin.join("uname");
    std::fs::write(
        &uname,
        "#!/bin/sh\ncase \"$1\" in\n  -s) printf 'Darwin\\n' ;;\n  -m) printf 'arm64\\n' ;;\n  *) printf 'Darwin\\n' ;;\nesac\n",
    )
    .expect("fake uname");
    support::make_executable(&uname);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let (code, stdout, stderr) = run_install(
        &home,
        "http://127.0.0.1:1/releases",
        &[],
        &[("PATH", OsStr::new(&path))],
    );
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("unsupported platform"), "{stderr}");
    assert!(stderr.contains("Linux x86_64"), "{stderr}");
}

#[test]
fn help_prints_usage_without_network() {
    let directory = TestDir::new("install-help");
    let home = home(&directory);
    let (code, stdout, stderr) =
        run_install(&home, "http://127.0.0.1:1/releases", &["--help"], &[]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Usage: install.sh"), "{stdout}");
    assert!(stdout.contains("--beta"), "{stdout}");
    assert!(stdout.contains("--uninstall"), "{stdout}");
}

#[test]
fn shellcheck_is_clean_when_available() {
    let available = Command::new("shellcheck").arg("--version").output();
    if available.is_err() {
        eprintln!("skipping shellcheck_is_clean_when_available: shellcheck not installed");
        return;
    }
    let script = install_script();
    let output = Command::new("shellcheck")
        .arg("-s")
        .arg("sh")
        .arg(&script)
        .output()
        .expect("failed to run shellcheck");
    assert!(
        output.status.success(),
        "shellcheck reported problems:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
