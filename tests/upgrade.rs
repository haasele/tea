//! Offline tests for `tea upgrade`: the release API and the tarballs come from
//! a local HTTP server, and the replaced executable is a temporary file.
//!
//! No test reaches the network or touches the real installed binary.

mod support;

use std::path::Path;
use std::process::{Command, Output};

use support::{
    latest_release, publish_release, publish_release_with_bad_checksum, release_list, ReleaseSpec,
    TestDir, TestServer,
};

fn output_parts(output: Output) -> (i32, String, String) {
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn run_with_url(url: &str, target: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_tea"))
        .args(args)
        .env("TEA_UPDATE_API_URL", url)
        .env("TEA_UPDATE_TARGET", target)
        .env("NO_PROXY", "*")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .expect("failed to spawn tea");
    output_parts(output)
}

fn run(server: &TestServer, target: &Path, args: &[&str]) -> (i32, String, String) {
    run_with_url(&server.url("/releases"), target, args)
}

fn old_binary(dir: &TestDir) -> std::path::PathBuf {
    dir.write_executable("tea", "#!/bin/sh\nprintf 'tea 0.1.0\\n'\n")
}

fn registered(server: &TestServer, releases: &[ReleaseSpec]) {
    server.route(
        "/releases",
        "application/json",
        release_list(server, releases).into_bytes(),
    );
}

#[test]
fn check_reports_an_available_update() {
    let directory = TestDir::new("check-update");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.4.0")]);

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--check"]);
    assert_eq!(code, 10, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Update available"), "{stdout}");
    assert!(stdout.contains("0.1.0"), "{stdout}");
    assert!(stdout.contains("0.4.0"), "{stdout}");
}

#[test]
fn check_is_zero_when_up_to_date() {
    let directory = TestDir::new("check-current");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.1.0")]);

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--check"]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("up to date"), "{stdout}");
}

#[test]
fn stable_selection_ignores_prereleases() {
    let directory = TestDir::new("select-stable");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(
        &server,
        &[
            ReleaseSpec::stable("v0.4.0"),
            ReleaseSpec::beta("v0.5.0-beta.1"),
        ],
    );

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--check"]);
    assert_eq!(code, 10, "stderr: {stderr}");
    assert!(stdout.contains("0.4.0"), "{stdout}");
    assert!(!stdout.contains("0.5.0-beta.1"), "{stdout}");
}

#[test]
fn beta_selection_takes_the_highest_semver_prerelease() {
    let directory = TestDir::new("select-beta");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(
        &server,
        &[
            ReleaseSpec::stable("v0.4.0"),
            ReleaseSpec::beta("v0.5.0-beta.1"),
            ReleaseSpec::beta("v0.5.0-beta.2"),
        ],
    );

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--beta", "--check"]);
    assert_eq!(code, 10, "stderr: {stderr}");
    assert!(stdout.contains("0.5.0-beta.2"), "{stdout}");
    assert!(!stdout.contains("0.5.0-beta.1"), "{stdout}");
}

#[test]
fn a_stable_release_wins_over_its_betas() {
    let directory = TestDir::new("select-stable-wins");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(
        &server,
        &[
            ReleaseSpec::beta("v0.4.0-beta.2"),
            ReleaseSpec::stable("v0.4.0"),
        ],
    );

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--beta", "--check"]);
    assert_eq!(code, 10, "stderr: {stderr}");
    assert!(stdout.contains("0.4.0"), "{stdout}");
    assert!(!stdout.contains("beta"), "{stdout}");
}

#[test]
fn checksum_mismatch_aborts_without_touching_the_binary() {
    let directory = TestDir::new("checksum");
    let target = old_binary(&directory);
    let before = std::fs::read(&target).expect("old binary");
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.4.0")]);
    publish_release_with_bad_checksum(&server, "v0.4.0", "0.4.0", "abc1234");

    let (code, stdout, stderr) = run(&server, &target, &["upgrade"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("checksum mismatch"), "{stderr}");
    assert_eq!(std::fs::read(&target).expect("target"), before);
}

#[test]
fn successful_upgrade_replaces_the_binary_atomically() {
    let directory = TestDir::new("replace");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.4.0")]);
    publish_release(&server, "v0.4.0", "0.4.0", "abc1234");

    let (code, stdout, stderr) = run(&server, &target, &["upgrade"]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Updated tea 0.1.0 -> 0.4.0"), "{stdout}");
    assert!(stdout.contains("Hydro commit: abc1234"), "{stdout}");

    let output = Command::new(&target)
        .output()
        .expect("failed to run the replaced binary");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "tea 0.4.0\n");

    let leftovers: Vec<String> = std::fs::read_dir(directory.path())
        .expect("read temp dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".upgrade-") || name.ends_with(".old"))
        .collect();
    assert!(leftovers.is_empty(), "leftover files: {leftovers:?}");
}

#[test]
fn downgrade_requires_force() {
    let directory = TestDir::new("downgrade");
    let target = old_binary(&directory);
    let before = std::fs::read(&target).expect("old binary");
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.0.9")]);
    publish_release(&server, "v0.0.9", "0.0.9", "old1234");

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--version", "v0.0.9"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("--force"), "{stderr}");
    assert_eq!(std::fs::read(&target).expect("target"), before);

    let (code, stdout, stderr) = run(
        &server,
        &target,
        &["upgrade", "--version", "v0.0.9", "--force"],
    );
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Downgraded tea 0.1.0 -> 0.0.9"), "{stdout}");
    let output = Command::new(&target)
        .output()
        .expect("failed to run the replaced binary");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "tea 0.0.9\n");
}

#[test]
fn pinned_version_must_exist() {
    let directory = TestDir::new("pin-missing");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.4.0")]);

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--version", "v9.9.9"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("not found"), "{stderr}");
}

#[test]
fn missing_platform_asset_is_reported() {
    let directory = TestDir::new("missing-asset");
    let target = old_binary(&directory);
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::without_assets("v0.4.0")]);

    let (code, stdout, stderr) = run(&server, &target, &["upgrade"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("x86_64-unknown-linux-gnu"), "{stderr}");
    assert!(stderr.contains("asset"), "{stderr}");
}

#[test]
fn offline_error_is_friendly() {
    let directory = TestDir::new("offline");
    let target = old_binary(&directory);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);

    let url = format!("http://127.0.0.1:{port}/releases");
    let (code, stdout, stderr) = run_with_url(&url, &target, &["upgrade", "--check"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(
        stderr.contains("offline") || stderr.contains("network"),
        "{stderr}"
    );
}

#[test]
fn rate_limit_suggests_a_token() {
    let directory = TestDir::new("rate-limit");
    let target = old_binary(&directory);
    let server = TestServer::start();
    server.route_status("/releases", 403, "text/plain", b"rate limit".to_vec());

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--check"]);
    assert_ne!(code, 0, "stdout: {stdout}");
    assert!(stderr.contains("rate limit"), "{stderr}");
    assert!(stderr.contains("GITHUB_TOKEN"), "{stderr}");
}

#[test]
fn dry_run_reports_but_does_not_replace() {
    let directory = TestDir::new("dry-run");
    let target = old_binary(&directory);
    let before = std::fs::read(&target).expect("old binary");
    let server = TestServer::start();
    registered(&server, &[ReleaseSpec::stable("v0.4.0")]);
    publish_release(&server, "v0.4.0", "0.4.0", "abc1234");

    let (code, stdout, stderr) = run(&server, &target, &["upgrade", "--dry-run"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Would update"), "{stdout}");
    assert!(stdout.contains("0.4.0"), "{stdout}");
    assert_eq!(std::fs::read(&target).expect("target"), before);
}

#[test]
fn latest_endpoint_is_not_required_by_upgrade() {
    // `tea upgrade` always reads the list endpoint; the `latest` route is only
    // used by install.sh. This guards against an accidental dependency.
    let directory = TestDir::new("no-latest");
    let target = old_binary(&directory);
    let server = TestServer::start();
    let releases = [ReleaseSpec::stable("v0.1.0")];
    registered(&server, &releases);
    server.route(
        "/releases/latest",
        "application/json",
        latest_release(&server, &releases[0]).into_bytes(),
    );

    let (code, _stdout, _stderr) = run(&server, &target, &["upgrade", "--check"]);
    assert_eq!(code, 0);
}
