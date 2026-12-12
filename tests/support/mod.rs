//! Shared helpers for the offline release tests: a temp directory, a tiny
//! HTTP server and a tarball builder.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// An isolated directory for a single test, removed on drop.
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(name: &str) -> TestDir {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tea-release-test-{}-{name}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("failed to create test temp dir");
        TestDir { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("failed to create a parent directory");
        }
        std::fs::write(&path, contents).expect("failed to write a test file");
        path
    }

    pub fn write_executable(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.write(name, contents);
        make_executable(&path);
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(unix)]
pub fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(path)
        .unwrap_or_else(|error| panic!("cannot stat '{}': {error}", path.display()))
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
        .unwrap_or_else(|error| panic!("cannot chmod '{}': {error}", path.display()));
}

#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

struct Route {
    status: u16,
    content_type: String,
    body: Vec<u8>,
}

/// A local HTTP server that serves the routes registered by a test.
pub struct TestServer {
    address: SocketAddr,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    pub fn start() -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("cannot bind the test HTTP server");
        listener
            .set_nonblocking(true)
            .expect("cannot make the test HTTP server non-blocking");
        let address = listener
            .local_addr()
            .expect("cannot read the server address");
        let routes = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let thread_routes = Arc::clone(&routes);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &thread_routes),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });

        TestServer {
            address,
            routes,
            stop,
            handle: Some(handle),
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.address, path)
    }

    pub fn route(&self, path: &str, content_type: &str, body: Vec<u8>) {
        self.route_status(path, 200, content_type, body);
    }

    pub fn route_status(&self, path: &str, status: u16, content_type: &str, body: Vec<u8>) {
        self.routes.lock().unwrap().insert(
            path.to_string(),
            Route {
                status,
                content_type: content_type.to_string(),
                body,
            },
        );
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the accept loop so the thread notices the stop flag.
        let _ = TcpStream::connect(self.address);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve(mut stream: TcpStream, routes: &Arc<Mutex<HashMap<String, Route>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
                if request.len() > 16 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let request = String::from_utf8_lossy(&request);
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let path = path.split('?').next().unwrap_or(path);

    let (status, content_type, body) = {
        let routes = routes.lock().unwrap();
        match routes.get(path) {
            Some(route) => (route.status, route.content_type.clone(), route.body.clone()),
            None => (404, String::from("text/plain"), Vec::new()),
        }
    };

    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

/// Builds a gzip-compressed release tarball with a fake `tea` executable.
pub fn tarball(tag: &str, version: &str, hydro: &str) -> Vec<u8> {
    let directory = format!("tea-{tag}-x86_64-unknown-linux-gnu");
    let script = format!("#!/bin/sh\nprintf 'tea {version}\\n'\n");
    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        append(
            &mut builder,
            &format!("{directory}/tea"),
            script.as_bytes(),
            0o755,
        );
        append(
            &mut builder,
            &format!("{directory}/HYDRO_COMMIT"),
            format!("{hydro}\n").as_bytes(),
            0o644,
        );
        builder.finish().expect("cannot finish the test tarball");
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&tar_bytes)
        .expect("cannot compress the test tarball");
    encoder.finish().expect("cannot finish the test tarball")
}

fn append(builder: &mut tar::Builder<&mut Vec<u8>>, path: &str, data: &[u8], mode: u32) {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_cksum();
    builder
        .append_data(&mut header, path, data)
        .expect("cannot append to the test tarball");
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest.iter() {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

pub fn asset_name(tag: &str) -> String {
    format!("tea-{tag}-x86_64-unknown-linux-gnu.tar.gz")
}

/// Registers the tarball and checksum routes for a release.
pub fn publish_release(server: &TestServer, tag: &str, version: &str, hydro: &str) {
    publish_release_with_checksum(server, tag, version, hydro, None);
}

/// Registers a release whose checksum does not match the tarball.
pub fn publish_release_with_bad_checksum(
    server: &TestServer,
    tag: &str,
    version: &str,
    hydro: &str,
) {
    publish_release_with_checksum(server, tag, version, hydro, Some("0".repeat(64)));
}

fn publish_release_with_checksum(
    server: &TestServer,
    tag: &str,
    version: &str,
    hydro: &str,
    checksum: Option<String>,
) {
    let name = asset_name(tag);
    let bytes = tarball(tag, version, hydro);
    let checksum = checksum.unwrap_or_else(|| sha256_hex(&bytes));
    server.route(
        &format!("/download/{tag}/{name}"),
        "application/gzip",
        bytes,
    );
    server.route(
        &format!("/download/{tag}/{name}.sha256"),
        "text/plain",
        format!("{checksum}  {name}\n").into_bytes(),
    );
}

/// A release entry for the API JSON.
pub struct ReleaseSpec {
    pub tag: String,
    pub prerelease: bool,
    pub with_assets: bool,
}

impl ReleaseSpec {
    pub fn stable(tag: &str) -> ReleaseSpec {
        ReleaseSpec {
            tag: tag.to_string(),
            prerelease: false,
            with_assets: true,
        }
    }

    pub fn beta(tag: &str) -> ReleaseSpec {
        ReleaseSpec {
            tag: tag.to_string(),
            prerelease: true,
            with_assets: true,
        }
    }

    pub fn without_assets(tag: &str) -> ReleaseSpec {
        ReleaseSpec {
            tag: tag.to_string(),
            prerelease: false,
            with_assets: false,
        }
    }
}

/// Builds the JSON array returned by the releases endpoint.
pub fn release_list(server: &TestServer, releases: &[ReleaseSpec]) -> String {
    let mut entries = Vec::new();
    for release in releases {
        entries.push(release_object(server, release));
    }
    serde_json::to_string(&entries).expect("cannot serialize the release list")
}

/// Builds the JSON object returned by the `latest` endpoint.
pub fn latest_release(server: &TestServer, release: &ReleaseSpec) -> String {
    serde_json::to_string(&release_object(server, release))
        .expect("cannot serialize the latest release")
}

fn release_object(server: &TestServer, release: &ReleaseSpec) -> serde_json::Value {
    let name = asset_name(&release.tag);
    let mut assets = Vec::new();
    if release.with_assets {
        assets.push(serde_json::json!({
            "name": name,
            "browser_download_url": server.url(&format!("/download/{}/{}", release.tag, name)),
        }));
        assets.push(serde_json::json!({
            "name": format!("{name}.sha256"),
            "browser_download_url": server.url(&format!(
                "/download/{}/{name}.sha256",
                release.tag
            )),
        }));
    }
    serde_json::json!({
        "tag_name": release.tag,
        "prerelease": release.prerelease,
        "draft": false,
        "assets": assets,
    })
}

/// The repository root, used to find `install.sh`.
pub fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
