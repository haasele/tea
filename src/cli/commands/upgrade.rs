//! `tea upgrade`: replace the running `tea` binary with a published release.
//!
//! The command reads the releases of `haasele/tea` from the GitHub API, picks
//! the newest stable (or, with `--beta`, the newest release including
//! prereleases), downloads the platform tarball with its `.sha256`, verifies
//! the checksum, smoke-tests the extracted binary and atomically replaces the
//! running executable. The API base URL can be overridden with
//! `TEA_UPDATE_API_URL` and the replacement target with `TEA_UPDATE_TARGET`,
//! so the whole flow is exercised offline in the tests.

use std::cmp::Ordering;
use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::cli::args::{parse_upgrade, UpgradeOptions, Verbosity};
use crate::cli::diag::ColorMode;
use crate::cli::help::VERSION;
use crate::cli::ui::caps::Capabilities;
use crate::cli::ui::steep::{Stage, SteepUi};
use crate::cli::{CliError, CliResult};

const DEFAULT_API_URL: &str = "https://api.github.com/repos/haasele/tea/releases";
const PLATFORM: &str = "x86_64-unknown-linux-gnu";
/// Platform name of the optimized build (x86-64-v3: AVX2, BMI2, FMA, glibc 2.35+).
const PLATFORM_V3: &str = "x86_64-v3-unknown-linux-gnu";

/// The build flavor this binary was released as: the modern build upgrades to
/// the modern asset, the default build to the default asset, so an upgrade
/// never moves a machine to a build it cannot run.
fn release_platform() -> &'static str {
    match option_env!("TEA_RELEASE_VARIANT") {
        Some("v3") => PLATFORM_V3,
        _ => PLATFORM,
    }
}
const MAX_API_BODY: u64 = 64 * 1024 * 1024;
const MAX_DOWNLOAD_BODY: u64 = 512 * 1024 * 1024;

pub(crate) fn cmd_upgrade(args: &[OsString], verbosity: Verbosity) -> CliResult {
    let options = parse_upgrade(args, verbosity)?;
    // The teacup animation only runs for a real install on an interactive
    // stderr; `--check` and `--dry-run` stay plain and instant.
    let animate = !options.check && !options.dry_run;
    let caps = Capabilities::detect(ColorMode::Auto, verbosity, !animate);
    let mut ui = SteepUi::start(&caps);
    ui.stage(Stage::Looking, "");
    let releases = fetch_releases()?;
    let release = select_release(&releases, &options)?;

    let current = parse_version(VERSION).ok_or_else(|| {
        CliError::new(
            2,
            format!("tea: upgrade: cannot parse the running version '{VERSION}'"),
        )
    })?;
    let comparison = release.version.cmp(&current);

    if options.version.is_some() && comparison == Ordering::Less && !options.force {
        return Err(CliError::new(
            1,
            format!(
                "tea: upgrade: {} is older than the running version {VERSION}\n\
                 hint: rerun with --force to downgrade",
                release.tag
            ),
        ));
    }

    let update = options.force || comparison == Ordering::Greater;
    if options.check {
        if update {
            println!(
                "Update available: {VERSION} -> {} ({})",
                release.version, release.tag
            );
            return Ok(ExitCode::from(10));
        }
        println!("tea {VERSION} is up to date");
        return Ok(ExitCode::SUCCESS);
    }
    if options.dry_run {
        if update {
            println!(
                "Would update tea {VERSION} -> {} ({})",
                release.version, release.tag
            );
        } else {
            println!("tea {VERSION} is up to date");
        }
        return Ok(ExitCode::SUCCESS);
    }
    if !update {
        ui.finish();
        println!("tea {VERSION} is up to date");
        return Ok(ExitCode::SUCCESS);
    }

    let (tarball, checksum) = platform_assets(release)?;
    let agent = http_agent();
    ui.stage(Stage::Fetching, &release.version.to_string());
    let archive = download(&agent, &tarball.url, &mut |done, total| {
        ui.bytes(done, total)
    })?;
    let checksum_text =
        String::from_utf8_lossy(&download(&agent, &checksum.url, &mut |_, _| {})?).into_owned();
    ui.stage(Stage::Verifying, "sha256");
    verify_checksum(&archive, &checksum_text, &tarball.name)?;

    ui.stage(Stage::Unpacking, "");
    let (directory, binary, hydro) = extract(&archive, &tarball.name)?;
    ui.stage(Stage::Testing, "--version");
    smoke_test(&binary, &release.version.to_string())?;
    ui.stage(Stage::Installing, "");
    let target = target_path()?;
    replace(&target, &binary)?;
    drop(directory);
    // `tea find` is part of tea: when it is installed, the new binary refreshes it to its own version.
    let mut find_warning = None;
    if super::find::tea_home().is_some_and(|home| super::find::installed(&home)) {
        ui.stage(Stage::Installing, "tea find");
        let refreshed = Command::new(&target).args(["find", "--install"]).output();
        match refreshed {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stderr);
                find_warning = Some(text.trim().lines().last().unwrap_or("failed").to_string());
            }
            Err(error) => find_warning = Some(error.to_string()),
        }
    }
    ui.stage(Stage::Installing, "");
    ui.bytes(1, Some(1));
    // Let the cup show full before it is cleared.
    std::thread::sleep(std::time::Duration::from_millis(350));
    ui.finish();

    let action = match comparison {
        Ordering::Greater => "Updated",
        Ordering::Less => "Downgraded",
        Ordering::Equal => "Reinstalled",
    };
    println!("{action} tea {VERSION} -> {}", release.version);
    if let Some(commit) = hydro {
        println!("Hydro commit: {commit}");
    }
    if let Some(warning) = find_warning {
        eprintln!(
            "tea: upgrade: tea find was not refreshed ({warning}); it is refreshed on its next use"
        );
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

/// A `MAJOR.MINOR.PATCH[-beta.N]` release tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    /// `None` for a stable release; `Some(n)` for `-beta.n`.
    beta: Option<u64>,
}

impl Version {
    fn parse(tag: &str) -> Option<Version> {
        let tag = tag.trim().strip_prefix('v').unwrap_or(tag.trim());
        let (core, prerelease) = match tag.split_once('-') {
            Some((core, prerelease)) => (core, Some(prerelease)),
            None => (tag, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let beta = match prerelease {
            None => None,
            Some(prerelease) => {
                let digits = prerelease.strip_prefix("beta")?;
                let digits = digits.strip_prefix('.').unwrap_or(digits);
                Some(if digits.is_empty() {
                    0
                } else {
                    digits.parse().ok()?
                })
            }
        };
        Some(Version {
            major,
            minor,
            patch,
            beta,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.beta, other.beta) {
                (None, None) => Ordering::Equal,
                // A stable release sorts above all of its prereleases.
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => left.cmp(&right),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(beta) = self.beta {
            write!(f, "-beta.{beta}")?;
        }
        Ok(())
    }
}

fn parse_version(tag: &str) -> Option<Version> {
    Version::parse(tag)
}

// ---------------------------------------------------------------------------
// GitHub releases
// ---------------------------------------------------------------------------

struct Asset {
    name: String,
    url: String,
}

struct Release {
    tag: String,
    version: Version,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

fn fetch_releases() -> Result<Vec<Release>, CliError> {
    let url = env::var("TEA_UPDATE_API_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_API_URL.to_string());

    let mut request = http_agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent());
    if let Some(token) = github_token() {
        request = request.header("Authorization", format!("Bearer {token}"));
    }

    let mut response = request
        .call()
        .map_err(|error| request_error("fetch the release list", &url, error))?;
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_API_BODY)
        .read_to_vec()
        .map_err(|error| {
            CliError::new(
                1,
                format!("tea: upgrade: cannot read the release list from '{url}': {error}"),
            )
        })?;
    parse_releases(&body)
}

fn parse_releases(body: &[u8]) -> Result<Vec<Release>, CliError> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|error| {
        CliError::new(
            1,
            format!("tea: upgrade: the release list is not valid JSON: {error}"),
        )
    })?;
    let entries = value.as_array().ok_or_else(|| {
        CliError::new(
            1,
            String::from("tea: upgrade: the GitHub response is not a release list"),
        )
    })?;

    let mut releases = Vec::new();
    for entry in entries {
        let Some(tag) = entry.get("tag_name").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(version) = parse_version(tag) else {
            continue;
        };
        let assets = entry
            .get("assets")
            .and_then(|value| value.as_array())
            .map(|assets| {
                assets
                    .iter()
                    .filter_map(|asset| {
                        Some(Asset {
                            name: asset.get("name")?.as_str()?.to_string(),
                            url: asset.get("browser_download_url")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        releases.push(Release {
            tag: tag.to_string(),
            version,
            prerelease: entry
                .get("prerelease")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            draft: entry
                .get("draft")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            assets,
        });
    }
    Ok(releases)
}

fn select_release<'a>(
    releases: &'a [Release],
    options: &UpgradeOptions,
) -> Result<&'a Release, CliError> {
    if let Some(pin) = &options.version {
        let wanted = normalize_tag(pin);
        return releases
            .iter()
            .filter(|release| !release.draft)
            .find(|release| normalize_tag(&release.tag) == wanted)
            .ok_or_else(|| {
                CliError::new(
                    1,
                    format!(
                        "tea: upgrade: release '{pin}' not found\n\
                         hint: pass --beta for prereleases or check the tag with \
                         `tea upgrade --check`"
                    ),
                )
            });
    }

    releases
        .iter()
        .filter(|release| !release.draft && (options.beta || !release.prerelease))
        .max_by(|left, right| left.version.cmp(&right.version))
        .ok_or_else(|| {
            CliError::new(
                1,
                String::from(
                    "tea: upgrade: no published releases found\n\
                     hint: pass --beta to include prereleases",
                ),
            )
        })
}

fn normalize_tag(tag: &str) -> String {
    if tag.starts_with('v') {
        tag.to_string()
    } else {
        format!("v{tag}")
    }
}

fn platform_assets(release: &Release) -> Result<(&Asset, &Asset), CliError> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Err(CliError::new(
            1,
            format!(
                "tea: upgrade: no matching asset for this platform\n\
                 only {PLATFORM} builds are published"
            ),
        ));
    }
    let name = format!("tea-{}-{}.tar.gz", release.tag, release_platform());
    let tarball = release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| {
            CliError::new(
                1,
                format!(
                    "tea: upgrade: release {} has no asset '{name}' for this platform\n\
                     only {PLATFORM} builds are published",
                    release.tag
                ),
            )
        })?;
    let checksum_name = format!("{name}.sha256");
    let checksum = release
        .assets
        .iter()
        .find(|asset| asset.name == checksum_name)
        .ok_or_else(|| {
            CliError::new(
                1,
                format!(
                    "tea: upgrade: release {} has no checksum asset '{checksum_name}'",
                    release.tag
                ),
            )
        })?;
    Ok((tarball, checksum))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

fn user_agent() -> String {
    format!("tea/{VERSION}")
}

fn github_token() -> Option<String> {
    env::var("GITHUB_TOKEN")
        .or_else(|_| env::var("GH_TOKEN"))
        .ok()
        .filter(|token| !token.trim().is_empty())
}

fn request_error(action: &str, url: &str, error: ureq::Error) -> CliError {
    match error {
        ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => CliError::new(
            1,
            format!(
                "tea: upgrade: cannot {action}: GitHub API rate limit reached\n\
                 hint: set GITHUB_TOKEN or GH_TOKEN to authenticate"
            ),
        ),
        ureq::Error::StatusCode(404) => CliError::new(
            1,
            format!("tea: upgrade: cannot {action}: '{url}' was not found"),
        ),
        ureq::Error::ConnectionFailed
        | ureq::Error::HostNotFound
        | ureq::Error::Io(_)
        | ureq::Error::Timeout(_) => CliError::new(
            1,
            format!(
                "tea: upgrade: cannot {action} from '{url}': network unavailable (offline?)\n\
                 hint: check your connection or set HTTPS_PROXY"
            ),
        ),
        other => CliError::new(
            1,
            format!("tea: upgrade: cannot {action} from '{url}': {other}"),
        ),
    }
}

fn download(
    agent: &ureq::Agent,
    url: &str,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, CliError> {
    use std::io::Read;
    let mut response = agent
        .get(url)
        .header("User-Agent", user_agent())
        .call()
        .map_err(|error| request_error("download", url, error))?;
    let total = response.body().content_length();
    let read_error = |error: &dyn std::fmt::Display| {
        CliError::new(1, format!("tea: upgrade: cannot read '{url}': {error}"))
    };
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD_BODY)
        .reader();
    let mut data = Vec::with_capacity(total.unwrap_or(0).min(MAX_DOWNLOAD_BODY) as usize);
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|error| read_error(&error))?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);
        progress(data.len() as u64, total);
    }
    Ok(data)
}

// ---------------------------------------------------------------------------
// Verification, extraction and replacement
// ---------------------------------------------------------------------------

fn verify_checksum(archive: &[u8], checksum: &str, asset: &str) -> Result<(), CliError> {
    let expected = checksum
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if expected.len() != 64
        || !expected
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(CliError::new(
            1,
            format!("tea: upgrade: malformed checksum file for '{asset}'"),
        ));
    }
    let actual = sha256_hex(archive);
    if actual != expected {
        return Err(CliError::new(
            1,
            format!(
                "tea: upgrade: checksum mismatch for '{asset}'\n\
                 expected {expected}\n\
                 actual   {actual}\n\
                 the download was discarded; the installed binary was not touched"
            ),
        ));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest.iter() {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// A unique temporary directory, removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new_in(base: &Path, prefix: &str) -> io::Result<TempDir> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        for _ in 0..32 {
            let serial = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
            let path = base.join(format!("{prefix}-{}-{serial}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(TempDir { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot create a temporary directory",
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Directories to unpack a release into, best first: next to the running binary
/// (the same filesystem the final rename needs, and never a small `tmpfs`), then
/// the system temporary directory.
fn extraction_bases() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Some(dir) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        bases.push(dir);
    }
    bases.push(env::temp_dir());
    bases
}

fn extract(archive: &[u8], asset: &str) -> Result<(TempDir, PathBuf, Option<String>), CliError> {
    extract_into(&extraction_bases(), archive, asset)
}

fn extract_into(
    bases: &[PathBuf],
    archive: &[u8],
    asset: &str,
) -> Result<(TempDir, PathBuf, Option<String>), CliError> {
    let mut last = String::new();
    let mut directory = None;
    for base in bases {
        let candidate = match TempDir::new_in(base, ".tea-upgrade") {
            Ok(candidate) => candidate,
            Err(error) => {
                last = format!(
                    "cannot create a temporary directory in '{}': {error}",
                    base.display()
                );
                continue;
            }
        };
        let decoder = flate2::read::GzDecoder::new(archive);
        let mut tar = tar::Archive::new(decoder);
        match tar.unpack(candidate.path()) {
            Ok(()) => {
                directory = Some(candidate);
                break;
            }
            // A full or read-only location: try the next one (the directory is
            // removed when `candidate` drops).
            Err(error) => {
                last = format!(
                    "cannot extract '{asset}' into '{}': {error}",
                    base.display()
                )
            }
        }
    }
    let directory = directory.ok_or_else(|| CliError::new(1, format!("tea: upgrade: {last}")))?;

    let inner = asset
        .strip_suffix(".tar.gz")
        .map(|name| directory.path().join(name))
        .unwrap_or_else(|| directory.path().to_path_buf());
    let binary = find_file(&inner, "tea").ok_or_else(|| {
        CliError::new(
            1,
            format!("tea: upgrade: '{asset}' does not contain a tea binary"),
        )
    })?;
    let hydro = find_file(&inner, "HYDRO_COMMIT")
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    Ok((directory, binary, hydro))
}

fn find_file(directory: &Path, name: &str) -> Option<PathBuf> {
    let mut subdirectories = Vec::new();
    for entry in fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        if path.is_file() {
            if path.file_name().and_then(|file| file.to_str()) == Some(name) {
                return Some(path);
            }
        } else if path.is_dir() {
            subdirectories.push(path);
        }
    }
    for directory in subdirectories {
        if let Some(found) = find_file(&directory, name) {
            return Some(found);
        }
    }
    None
}

fn smoke_test(binary: &Path, version: &str) -> Result<(), CliError> {
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| {
            CliError::new(
                1,
                format!(
                    "tea: upgrade: cannot smoke-test the downloaded binary '{}': {error}",
                    binary.display()
                ),
            )
        })?;
    if !output.status.success() {
        return Err(CliError::new(
            1,
            format!(
                "tea: upgrade: the downloaded binary failed `--version` ({})\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.contains(version) {
        return Err(CliError::new(
            1,
            format!(
                "tea: upgrade: the downloaded binary reports '{}', expected {version}",
                stdout.trim()
            ),
        ));
    }
    Ok(())
}

fn target_path() -> Result<PathBuf, CliError> {
    if let Some(path) = env::var_os("TEA_UPDATE_TARGET").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    env::current_exe().map_err(|error| {
        CliError::new(
            2,
            format!("tea: upgrade: cannot locate the running executable: {error}"),
        )
    })
}

/// Replaces `target` with `source` through a temporary file in the same
/// directory and an atomic rename.
fn replace(target: &Path, source: &Path) -> Result<(), CliError> {
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tea");
    let bytes = fs::read(source)
        .map_err(|error| io_failure("read the downloaded binary", source, error))?;

    let (temporary, mut file) = create_temporary(parent, name)?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(io_failure("write", &temporary, error));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&temporary);
            return Err(io_failure("set permissions on", &temporary, error));
        }
    }

    let backup = parent.join(format!("{name}.old"));
    let had_target = target.exists();
    if had_target {
        if let Err(error) = fs::copy(target, &backup) {
            let _ = fs::remove_file(&temporary);
            return Err(io_failure("keep a backup of", target, error));
        }
    }
    match fs::rename(&temporary, target) {
        Ok(()) => {
            if had_target {
                let _ = fs::remove_file(&backup);
            }
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            if had_target {
                let _ = fs::remove_file(&backup);
            }
            Err(io_failure("replace", target, error))
        }
    }
}

fn create_temporary(directory: &Path, name: &str) -> Result<(PathBuf, File), CliError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..32 {
        let serial = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
        let path = directory.join(format!(
            ".{name}.upgrade-{}-{serial}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(io_failure("create a temporary file in", directory, error)),
        }
    }
    Err(CliError::new(
        1,
        format!(
            "tea: upgrade: cannot create a temporary file in '{}'",
            directory.display()
        ),
    ))
}

fn io_failure(action: &str, path: &Path, error: io::Error) -> CliError {
    if error.kind() == io::ErrorKind::PermissionDenied {
        CliError::new(
            2,
            format!(
                "tea: upgrade: cannot {action} '{}': permission denied\n\
                 hint: the install directory is not writable; rerun with \
                 `sudo tea upgrade` or set TEA_UPDATE_TARGET",
                path.display()
            ),
        )
    } else {
        CliError::new(
            1,
            format!(
                "tea: upgrade: cannot {action} '{}': {error}",
                path.display()
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_archive(name: &str) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let body = b"#!/bin/sh\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, format!("{name}/tea"), &body[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn extraction_falls_back_when_the_first_location_is_unusable() {
        let name = "tea-v9.9.9-x86_64-unknown-linux-gnu";
        let archive = release_archive(name);
        let base = env::temp_dir().join(format!("tea-extract-test-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let missing = base.join("does-not-exist");
        let (directory, binary, _) = extract_into(
            &[missing, base.clone()],
            &archive,
            &format!("{name}.tar.gz"),
        )
        .unwrap();
        assert!(binary.is_file(), "{}", binary.display());
        assert!(binary.starts_with(&base) && directory.path().starts_with(&base));
        drop(directory);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn extraction_reports_the_last_failure_when_no_location_works() {
        let archive = release_archive("tea-v9.9.9-x");
        let missing = env::temp_dir().join("tea-extract-missing/none");
        let error = extract_into(&[missing], &archive, "tea-v9.9.9-x.tar.gz")
            .err()
            .unwrap();
        assert!(error
            .message
            .as_deref()
            .unwrap_or("")
            .contains("tea-extract-missing"));
    }

    #[test]
    fn semver_orders_stables_above_their_betas() {
        let stable = parse_version("v0.4.0").unwrap();
        let beta = parse_version("0.4.0-beta.2").unwrap();
        let earlier = parse_version("0.4.0-beta.1").unwrap();
        let next_beta = parse_version("0.4.0-beta.10").unwrap();
        assert!(earlier < beta);
        assert!(beta < next_beta);
        assert!(next_beta < stable);
        assert!(parse_version("v0.4.1").unwrap() > stable);
    }

    #[test]
    fn version_is_printed_without_the_tag_prefix() {
        assert_eq!(parse_version("v1.2.3").unwrap().to_string(), "1.2.3");
        assert_eq!(
            parse_version("v1.2.3-beta.4").unwrap().to_string(),
            "1.2.3-beta.4"
        );
    }

    #[test]
    fn rejects_unrelated_tags() {
        assert!(parse_version("nightly").is_none());
        assert!(parse_version("v1.2").is_none());
        assert!(parse_version("v1.2.3-rc.1").is_none());
    }

    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag: tag.to_string(),
            version: parse_version(tag).unwrap(),
            prerelease,
            draft: false,
            assets: Vec::new(),
        }
    }

    fn options(beta: bool) -> UpgradeOptions {
        UpgradeOptions {
            beta,
            check: false,
            version: None,
            force: false,
            dry_run: false,
            verbosity: Verbosity::Normal,
        }
    }

    #[test]
    fn stable_selection_skips_prereleases() {
        let releases = [release("v0.4.0", false), release("v0.5.0-beta.1", true)];
        let selected = select_release(&releases, &options(false)).unwrap();
        assert_eq!(selected.tag, "v0.4.0");
    }

    #[test]
    fn beta_selection_takes_the_highest_semver() {
        let releases = [
            release("v0.4.0", false),
            release("v0.5.0-beta.1", true),
            release("v0.5.0-beta.2", true),
        ];
        let selected = select_release(&releases, &options(true)).unwrap();
        assert_eq!(selected.tag, "v0.5.0-beta.2");
    }

    #[test]
    fn a_stable_release_beats_its_betas() {
        let releases = [release("v0.4.0-beta.2", true), release("v0.4.0", false)];
        let selected = select_release(&releases, &options(true)).unwrap();
        assert_eq!(selected.tag, "v0.4.0");
    }

    #[test]
    fn pinned_releases_accept_a_missing_v_prefix() {
        let releases = [release("v0.4.0", false)];
        let mut options = options(false);
        options.version = Some(String::from("0.4.0"));
        assert_eq!(select_release(&releases, &options).unwrap().tag, "v0.4.0");
    }

    #[test]
    fn checksum_mismatch_is_rejected() {
        let error = verify_checksum(b"payload", &format!("{}  asset", "0".repeat(64)), "asset")
            .expect_err("a mismatch must be rejected");
        assert!(error
            .message
            .unwrap_or_default()
            .contains("checksum mismatch"));
    }
}
