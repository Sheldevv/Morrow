//! End-to-end tests for multi-target fused MorrowVM builds, runtime download
//! and caching, safe extraction, and the boundary between pure-Morrow bytecode
//! fusion and native C-library builds.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use morrow_cli::runtime::{self, ArchiveFormat, RuntimeTarget};
use morrow_package::{hex, sha256, PackageBuilder, PackageManifest, PackageReader};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn release_tag() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-fused-targets-{label}-{}-{index}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp directory");
    directory
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent directory");
    }
    std::fs::write(path, bytes).expect("write file");
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn ok(output: &Output, context: &str) -> String {
    assert!(
        output.status.success(),
        "{context} failed:\nstdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

fn host_target() -> &'static RuntimeTarget {
    let id =
        runtime::host_runtime_target_id().expect("test host must be a supported runtime target");
    runtime::resolve_runtime_target(id).expect("host target exists")
}

fn other_targets() -> Vec<&'static RuntimeTarget> {
    runtime::runtime_targets()
        .iter()
        .filter(|target| target.id != host_target().id)
        .collect()
}

fn output_name(root: &Path, target: &RuntimeTarget, app: &str) -> PathBuf {
    root.join(target.id)
        .join(format!("{app}{}", runtime::executable_suffix(target)))
}

fn contains_marker(bytes: &[u8]) -> bool {
    let marker = b"MORROW-FUSE-IDLE";
    bytes.windows(marker.len()).any(|window| window == marker)
}

// ---------------------------------------------------------------------------
// Fixture runtime archives
// ---------------------------------------------------------------------------

fn host_runtime_bytes() -> &'static [u8] {
    static RUNTIME: OnceLock<Vec<u8>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            let raw = std::fs::read(env!("CARGO_BIN_EXE_morrow")).expect("read morrow binary");
            let stripped = strip_copy(&raw).unwrap_or(raw);
            assert!(
                contains_marker(&stripped),
                "host runtime fixture must carry the fused host marker"
            );
            stripped
        })
        .as_slice()
}

fn strip_copy(raw: &[u8]) -> Option<Vec<u8>> {
    let directory = temp_dir("strip-fixture");
    let source = directory.join("runtime");
    let stripped = directory.join("stripped");
    std::fs::write(&source, raw).ok()?;
    let status = Command::new("strip")
        .arg("-o")
        .arg(&stripped)
        .arg(&source)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok();
    let bytes = match status {
        Some(status) if status.success() => std::fs::read(&stripped).ok(),
        _ => {
            std::fs::write(&source, raw).ok()?;
            let status = Command::new("strip")
                .arg(&source)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .ok()?;
            if status.success() {
                std::fs::read(&source).ok()
            } else {
                None
            }
        }
    };
    let _ = std::fs::remove_dir_all(&directory);
    bytes.filter(|bytes| contains_marker(bytes))
}

fn fake_runtime_bytes(side_effect: Option<&Path>) -> Vec<u8> {
    match side_effect {
        Some(path) => format!(
            "#!/bin/sh\nprintf ran > '{}'\nexit 97\n# MORROW-FUSE-IDLE\n# MORROW-VMFUSE-1\0\n",
            path.display()
        )
        .into_bytes(),
        None => b"MORROW-FUSE-IDLE\0MORROW-VMFUSE-1\0fake-runtime".to_vec(),
    }
}

/// Small marker-bearing fixture with the platform executable header of the
/// target. It is used to check that fusion keeps the runtime format intact.
fn fake_runtime_with_format(target: &RuntimeTarget) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x140];
    match (target.platform, target.arch) {
        ("linux", arch) => {
            bytes[..4].copy_from_slice(b"\x7fELF");
            bytes[4] = 2; // 64-bit
            bytes[5] = 1; // little endian
            bytes[6] = 1; // ELF version
            let machine: u16 = if arch == "aarch64" { 183 } else { 62 };
            bytes[18..20].copy_from_slice(&machine.to_le_bytes());
        }
        ("macos", arch) => {
            bytes[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]); // MH_MAGIC_64
            let cpu: u32 = if arch == "aarch64" {
                0x0100_000c
            } else {
                0x0100_0007
            };
            bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        }
        ("windows", _) => {
            bytes[..2].copy_from_slice(b"MZ");
            let pe_offset = 0x80usize;
            bytes[0x3c..0x40].copy_from_slice(&(pe_offset as u32).to_le_bytes());
            bytes[pe_offset..pe_offset + 4].copy_from_slice(b"PE\0\0");
            bytes[pe_offset + 4..pe_offset + 6].copy_from_slice(&0x8664u16.to_le_bytes());
        }
        _ => {}
    }
    let marker = b"MORROW-FUSE-IDLE\0";
    let start = bytes.len() - marker.len();
    bytes[start..].copy_from_slice(marker);
    bytes
}

fn assert_target_executable_format(bytes: &[u8], target: &RuntimeTarget) -> bool {
    match (target.platform, target.arch) {
        ("linux", arch) => {
            let machine = u16::from_le_bytes([bytes[18], bytes[19]]);
            bytes.starts_with(b"\x7fELF") && machine == if arch == "aarch64" { 183 } else { 62 }
        }
        ("macos", arch) => {
            let cpu = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            bytes[..4] == [0xcf, 0xfa, 0xed, 0xfe]
                && cpu
                    == if arch == "aarch64" {
                        0x0100_000c
                    } else {
                        0x0100_0007
                    }
        }
        ("windows", _) => {
            let pe_offset =
                u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
            bytes.starts_with(b"MZ")
                && bytes.get(pe_offset..pe_offset + 4) == Some(b"PE\0\0".as_slice())
                && u16::from_le_bytes([bytes[pe_offset + 4], bytes[pe_offset + 5]]) == 0x8664
        }
        _ => false,
    }
}

fn tar_header(name: &str, size: usize, mode: u32) -> [u8; 512] {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    let mode_text = format!("{mode:07o}\0");
    header[100..108].copy_from_slice(mode_text.as_bytes());
    let uid = b"0000000\0";
    header[108..116].copy_from_slice(uid);
    header[116..124].copy_from_slice(uid);
    let size_text = format!("{size:011o}\0");
    header[124..136].copy_from_slice(size_text.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let checksum: u64 = header.iter().map(|byte| *byte as u64).sum();
    let checksum_text = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(checksum_text.as_bytes());
    header
}

fn tar_gz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    let mut raw = Vec::new();
    for (name, bytes, mode) in entries {
        raw.extend_from_slice(&tar_header(name, bytes.len(), *mode));
        raw.extend_from_slice(bytes);
        let padding = (512 - (bytes.len() % 512)) % 512;
        raw.extend(std::iter::repeat(0u8).take(padding));
    }
    raw.extend(std::iter::repeat(0u8).take(1024));
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw).expect("gzip tar");
    encoder.finish().expect("finish gzip")
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn zip_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let local_offset = out.len() as u32;
        let crc = crc32(data);
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    let count = entries.len() as u16;
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn archive_for_target(target: &RuntimeTarget, runtime: &[u8]) -> Vec<u8> {
    let root = format!("morrowvm-{}-{}", target.platform, target.arch);
    let executable = format!("{root}/{}", target.executable);
    let readme = format!("{root}/README.md");
    match target.format {
        ArchiveFormat::TarGz => tar_gz(&[
            (&readme, b"fixture runtime\n".as_slice(), 0o644),
            (&executable, runtime, 0o755),
        ]),
        ArchiveFormat::Zip => zip_stored(&[
            (&readme, b"fixture runtime\n".as_slice()),
            (&executable, runtime),
        ]),
    }
}

fn host_archive() -> Vec<u8> {
    static ARCHIVE: OnceLock<Vec<u8>> = OnceLock::new();
    ARCHIVE
        .get_or_init(|| archive_for_target(host_target(), host_runtime_bytes()))
        .clone()
}

fn default_archives(side_effect: Option<&Path>) -> HashMap<String, Vec<u8>> {
    let mut archives = HashMap::new();
    for target in runtime::runtime_targets() {
        let bytes = if runtime::is_host_runtime_target(target.id) {
            host_archive()
        } else {
            archive_for_target(target, &fake_runtime_bytes(side_effect))
        };
        archives.insert(target.archive.to_string(), bytes);
    }
    archives
}

// ---------------------------------------------------------------------------
// Minimal local HTTP release server
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct MockOptions {
    include_sums: bool,
    include_digest: bool,
    checksum_overrides: HashMap<String, String>,
}

impl Default for MockOptions {
    fn default() -> Self {
        MockOptions {
            include_sums: true,
            include_digest: false,
            checksum_overrides: HashMap::new(),
        }
    }
}

struct MockReleaseServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockReleaseServer {
    fn start(
        tag: &str,
        archives: HashMap<String, Vec<u8>>,
        options: MockOptions,
    ) -> MockReleaseServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock release server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local address");
        let base = format!("http://127.0.0.1:{}", addr.port());

        let mut checksums: HashMap<String, String> = HashMap::new();
        for (name, bytes) in &archives {
            checksums.insert(name.clone(), hex(&sha256(bytes)));
        }
        for (name, checksum) in &options.checksum_overrides {
            checksums.insert(name.clone(), checksum.clone());
        }

        let mut assets = Vec::new();
        let mut archive_names: Vec<&String> = archives.keys().collect();
        archive_names.sort();
        for name in &archive_names {
            let bytes = archives.get(*name).unwrap();
            let checksum = checksums.get(*name).cloned().unwrap_or_default();
            let mut asset = serde_json::json!({
                "name": name,
                "browser_download_url": format!("{base}/download/{name}"),
                "size": bytes.len(),
            });
            if options.include_digest {
                asset["digest"] = serde_json::json!(format!("sha256:{checksum}"));
            }
            assets.push(asset);
        }
        if options.include_sums {
            assets.push(serde_json::json!({
                "name": "SHA256SUMS",
                "browser_download_url": format!("{base}/download/SHA256SUMS"),
                "size": 0,
            }));
        }
        let metadata = serde_json::json!({
            "tag_name": tag,
            "assets": assets,
        });
        let metadata_bytes = serde_json::to_vec(&metadata).expect("serialize metadata");
        let mut routes: HashMap<String, (u16, Vec<u8>, &'static str)> = HashMap::new();
        routes.insert(
            format!("/repos/Sheldevv/Morrow/releases/tags/{tag}"),
            (200, metadata_bytes, "application/json"),
        );
        for (name, bytes) in &archives {
            routes.insert(
                format!("/download/{name}"),
                (200, bytes.clone(), "application/octet-stream"),
            );
        }
        if options.include_sums {
            let mut text = String::new();
            let mut names: Vec<&String> = checksums.keys().collect();
            names.sort();
            for name in names {
                if let Some(hash) = checksums.get(name) {
                    text.push_str(&format!("{hash}  {name}\n"));
                }
            }
            routes.insert(
                "/download/SHA256SUMS".to_string(),
                (200, text.into_bytes(), "text/plain"),
            );
        }

        let routes = Arc::new(routes);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_routes = routes;
        let thread_requests = requests.clone();
        let thread_shutdown = shutdown.clone();
        let handle = thread::spawn(move || {
            while !thread_shutdown.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = handle_connection(stream, &thread_routes, &thread_requests);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        MockReleaseServer {
            addr,
            requests,
            shutdown,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("request log").clone()
    }
}

impl Drop for MockReleaseServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    routes: &HashMap<String, (u16, Vec<u8>, &'static str)>,
    requests: &Mutex<Vec<String>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let path = line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }
    requests.lock().expect("request log").push(path.clone());
    let (status, body, content_type) = routes
        .get(&path)
        .map(|(status, body, content_type)| (*status, body.as_slice(), *content_type))
        .unwrap_or((404, b"not found".as_slice(), "text/plain"));
    let reason = if status == 200 { "OK" } else { "Not Found" };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

// ---------------------------------------------------------------------------
// Command helpers
// ---------------------------------------------------------------------------

fn morrow(
    project: &Path,
    home: &Path,
    server: Option<&MockReleaseServer>,
    args: &[&str],
) -> Output {
    morrow_with_env(project, home, server, args, &[])
}

fn morrow_with_env(
    project: &Path,
    home: &Path,
    server: Option<&MockReleaseServer>,
    args: &[&str],
    envs: &[(&str, &str)],
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_morrow"));
    command
        .args(args)
        .current_dir(project)
        .env("MORROW_HOME", home)
        .env("HOME", home)
        .env("MORROW_RUNTIME_TAG", release_tag())
        .env_remove("MORROW_OFFLINE")
        .env_remove("MORROW_NO_DOWNLOAD")
        .env_remove("MORROW_RUNTIME_METADATA");
    for target in morrow_native::target::TARGETS {
        command.env_remove(target.cc_env());
    }
    for (key, value) in envs {
        command.env(key, value);
    }
    match server {
        Some(server) => {
            command.env("MORROW_RELEASE_API_BASE", server.base_url());
        }
        None => {
            command.env("MORROW_RELEASE_API_BASE", "http://127.0.0.1:9");
        }
    }
    command
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn write_hello(project: &Path) {
    write(
        &project.join("hello.morrow"),
        "fn main() {\n    print(\"hello fused world\")\n}\n",
    );
}

fn assert_no_side_effect(path: &Path) {
    assert!(
        !path.exists(),
        "foreign runtime was executed as part of packaging: {} exists",
        path.display()
    );
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn multi_target_fused_build_runs_host_and_never_executes_foreign_runtime() {
    let base = temp_dir("multi");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"MyApplication\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(
        &project.join("src/main.morrow"),
        "fn main() {\n    print(\"multi ok\")\n}\n",
    );
    let side_effect = base.join("FOREIGN_EXECUTED");
    let archives = default_archives(Some(&side_effect));
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let host = host_target();
    let foreign = other_targets()
        .into_iter()
        .find(|target| target.id == "windows-x86_64")
        .unwrap_or_else(|| other_targets()[0]);

    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "--target",
            foreign.id,
            "src/main.morrow",
        ],
    );
    let text = ok(&output, "multi-target build");
    assert!(
        text.contains(&format!("built fused executable for {}", host.id)),
        "{text}"
    );
    assert!(
        text.contains(&format!("built fused executable for {}", foreign.id)),
        "{text}"
    );
    assert!(text.contains("prebuilt MorrowVM runtime"), "{text}");
    assert!(text.contains("MPK payload"), "{text}");

    let host_output = output_name(&project.join("dist"), host, "MyApplication");
    let foreign_output = output_name(&project.join("dist"), foreign, "MyApplication");
    assert!(host_output.is_file(), "missing {}", host_output.display());
    assert!(
        foreign_output.is_file(),
        "missing {}",
        foreign_output.display()
    );
    let run = Command::new(&host_output)
        .output()
        .expect("run host fused app");
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "multi ok\n");
    assert_no_side_effect(&side_effect);

    let foreign_bytes = std::fs::read(&foreign_output).unwrap();
    let payload = morrow_bytecode::embedded_payload(&foreign_bytes).expect("foreign fused payload");
    assert_eq!(
        morrow_bytecode::decode(payload).unwrap().source_name,
        "src/main.morrow"
    );
    assert!(
        !foreign_bytes
            .windows(b"MORROW-FUSE-IDLE".len())
            .any(|window| window == b"MORROW-FUSE-IDLE"),
        "fused runtime copy must have its marker rewritten"
    );

    let requests = server.requests();
    let metadata_requests = requests
        .iter()
        .filter(|path| path.contains("/releases/tags/"))
        .count();
    let sums_requests = requests
        .iter()
        .filter(|path| path.ends_with("SHA256SUMS"))
        .count();
    let host_downloads = requests
        .iter()
        .filter(|path| path.ends_with(&host.archive))
        .count();
    let foreign_downloads = requests
        .iter()
        .filter(|path| path.ends_with(&foreign.archive))
        .count();
    assert_eq!(metadata_requests, 1, "{requests:?}");
    assert_eq!(sums_requests, 1, "{requests:?}");
    assert_eq!(host_downloads, 1, "{requests:?}");
    assert_eq!(foreign_downloads, 1, "{requests:?}");
    assert!(
        requests.iter().all(|path| {
            path.contains("/releases/tags/")
                || path.ends_with("SHA256SUMS")
                || path.ends_with(&host.archive)
                || path.ends_with(&foreign.archive)
        }),
        "unexpected release requests: {requests:?}"
    );

    for target in [host, foreign] {
        let cache = home
            .join("cache/runtimes")
            .join(release_tag())
            .join(target.id);
        assert!(
            cache.join("current.json").is_file(),
            "missing cache pointer for {}",
            target.id
        );
        let text = std::fs::read_to_string(cache.join("current.json")).unwrap();
        assert!(text.contains(target.archive), "{text}");
    }
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn all_five_targets_build_with_correct_names_and_payloads() {
    let base = temp_dir("all");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("app.morrow"),
        "fn main() {\n    print(\"all five ok\")\n}\n",
    );
    let side_effect = base.join("FOREIGN_EXECUTED");
    let archives = default_archives(Some(&side_effect));
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let out = base.join("out");
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            "all",
            "-o",
            out.to_str().unwrap(),
            "app.morrow",
        ],
    );
    let text = ok(&output, "all five targets");
    for target in runtime::runtime_targets() {
        assert!(
            text.contains(&format!("built fused executable for {}", target.id)),
            "{text}"
        );
        let path = output_name(&out, target, "app");
        assert!(path.is_file(), "missing {}", path.display());
        let bytes = std::fs::read(&path).unwrap();
        let payload = morrow_bytecode::embedded_payload(&bytes)
            .unwrap_or_else(|| panic!("missing payload for {}", target.id));
        assert!(morrow_bytecode::decode(payload).is_ok());
    }
    assert!(out.join("windows-x86_64/app.exe").is_file());
    assert!(out.join("linux-x86_64/app").is_file());
    assert!(out.join("linux-aarch64/app").is_file());
    assert!(out.join("macos-x86_64/app").is_file());
    assert!(out.join("macos-aarch64/app").is_file());
    assert_no_side_effect(&side_effect);

    let host_output = output_name(&out, host_target(), "app");
    let run = Command::new(&host_output)
        .output()
        .expect("run host output");
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "all five ok\n");

    let requests = server.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|path| path.contains("/releases/tags/"))
            .count(),
        1,
        "{requests:?}"
    );
    assert_eq!(
        requests
            .iter()
            .filter(|path| path.ends_with("SHA256SUMS"))
            .count(),
        1,
        "{requests:?}"
    );
    for target in runtime::runtime_targets() {
        assert_eq!(
            requests
                .iter()
                .filter(|path| path.ends_with(target.archive))
                .count(),
            1,
            "{}: {requests:?}",
            target.id
        );
    }
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn every_target_output_keeps_its_platform_executable_format() {
    let base = temp_dir("formats");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("format.morrow"),
        "fn main() {\n    print(\"formats\")\n}\n",
    );
    let mut archives = HashMap::new();
    for target in runtime::runtime_targets() {
        let runtime = fake_runtime_with_format(target);
        archives.insert(
            target.archive.to_string(),
            archive_for_target(target, &runtime),
        );
    }
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let out = base.join("out");
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            "all",
            "-o",
            out.to_str().unwrap(),
            "format.morrow",
        ],
    );
    ok(&output, "format-preserving all-target build");
    for target in runtime::runtime_targets() {
        let path = output_name(&out, target, "format");
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|error| panic!("{target_id}: {error}", target_id = target.id));
        assert!(
            assert_target_executable_format(&bytes, target),
            "target {} output does not preserve the target executable header (first bytes: {:02x?})",
            target.id,
            &bytes[..16.min(bytes.len())]
        );
        let payload = morrow_bytecode::embedded_payload(&bytes).expect("fused payload");
        assert!(morrow_bytecode::decode(payload).is_ok());
    }
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn single_target_default_output_digest_metadata_and_explicit_output() {
    let base = temp_dir("single");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let mut archives = HashMap::new();
    archives.insert(host_target().archive.to_string(), host_archive());
    let server = MockReleaseServer::start(
        &release_tag(),
        archives,
        MockOptions {
            include_sums: false,
            include_digest: true,
            checksum_overrides: HashMap::new(),
        },
    );
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
        ],
    );
    let text = ok(&output, "single target build");
    assert!(text.contains("MorrowVM runtime"), "{text}");
    let default_output = output_name(&project.join("dist"), host_target(), "hello");
    assert!(
        default_output.is_file(),
        "missing {}",
        default_output.display()
    );
    let run = Command::new(&default_output).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "digest metadata must avoid SHA256SUMS fetch: {requests:?}"
    );
    assert!(requests.iter().any(|path| path.contains("/releases/tags/")));
    assert!(requests
        .iter()
        .any(|path| path.ends_with(host_target().archive)));

    let explicit = base.join("custom-name");
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            explicit.to_str().unwrap(),
        ],
    );
    ok(&output, "explicit output build");
    assert!(explicit.is_file());
    assert_eq!(
        server.requests().len(),
        2,
        "cache reuse must not make requests"
    );
    let run = Command::new(&explicit).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn runtime_cache_reuse_offline_integrity_and_no_download() {
    let base = temp_dir("cache");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let mut archives = HashMap::new();
    archives.insert(host_target().archive.to_string(), host_archive());
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());

    let first = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
        ],
    );
    ok(&first, "first cached build");
    let first_requests = server.requests().len();
    assert!(first_requests >= 2, "{:?}", server.requests());

    let second = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            base.join("second").to_str().unwrap(),
        ],
    );
    ok(&second, "second cached build");
    assert_eq!(
        server.requests().len(),
        first_requests,
        "valid cache must not cause metadata or archive requests"
    );

    let offline = morrow(
        &project,
        &home,
        None,
        &[
            "build",
            "--fused",
            "--offline",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            base.join("offline").to_str().unwrap(),
        ],
    );
    ok(&offline, "offline cached build");
    let run = Command::new(base.join("offline")).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");

    // Offline with an empty cache fails clearly.
    let empty_home = base.join("empty-home");
    let missing = morrow(
        &project,
        &empty_home,
        None,
        &[
            "build",
            "--fused",
            "--offline",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            base.join("missing-offline").to_str().unwrap(),
        ],
    );
    assert_eq!(missing.status.code(), Some(1));
    let message = stderr(&missing);
    assert!(message.contains("offline build"), "{message}");
    assert!(
        message.contains("no valid cached MorrowVM runtime"),
        "{message}"
    );
    assert!(message.contains(host_target().id), "{message}");
    assert!(!base.join("missing-offline").exists());

    // Automatic downloads can be disabled; missing cache makes no request.
    server.requests.lock().unwrap().clear();
    let no_download = morrow(
        &project,
        &empty_home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--no-download",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            base.join("missing-no-download").to_str().unwrap(),
        ],
    );
    assert_eq!(no_download.status.code(), Some(1));
    assert!(
        stderr(&no_download).contains("automatic downloads are disabled"),
        "{}",
        stderr(&no_download)
    );
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!base.join("missing-no-download").exists());

    // Tampering with a cached executable is detected offline instead of being
    // silently packaged.
    let cache_target = home
        .join("cache/runtimes")
        .join(release_tag())
        .join(host_target().id);
    let mut cached_executables = Vec::new();
    collect_files_named(
        &cache_target,
        host_target().executable,
        &mut cached_executables,
    );
    assert!(!cached_executables.is_empty(), "expected cached executable");
    let mut tampered = std::fs::read(&cached_executables[0]).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    std::fs::write(&cached_executables[0], tampered).unwrap();
    let rejected = morrow(
        &project,
        &home,
        None,
        &[
            "build",
            "--fused",
            "--offline",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            base.join("tampered-cache").to_str().unwrap(),
        ],
    );
    assert_eq!(rejected.status.code(), Some(1));
    assert!(
        stderr(&rejected).contains("no valid cached MorrowVM runtime"),
        "{}",
        stderr(&rejected)
    );
    assert!(!base.join("tampered-cache").exists());
    let _ = std::fs::remove_dir_all(base);
}

fn collect_files_named(directory: &Path, name: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_named(&path, name, out);
        } else if path.file_name().and_then(|value| value.to_str()) == Some(name) {
            out.push(path);
        }
    }
}

#[test]
fn checksum_mismatch_and_corrupt_archive_are_rejected_without_poisoning_cache() {
    let base = temp_dir("integrity-download");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let host = host_target();
    let mut archives = HashMap::new();
    archives.insert(host.archive.to_string(), host_archive());
    let mut overrides = HashMap::new();
    overrides.insert(host.archive.to_string(), "0".repeat(64));
    let server = MockReleaseServer::start(
        &release_tag(),
        archives,
        MockOptions {
            include_sums: true,
            include_digest: false,
            checksum_overrides: overrides,
        },
    );
    let bad_checksum = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "hello.morrow",
            "-o",
            base.join("bad-checksum").to_str().unwrap(),
        ],
    );
    assert_eq!(bad_checksum.status.code(), Some(1));
    assert!(
        stderr(&bad_checksum).contains("SHA-256 mismatch"),
        "{}",
        stderr(&bad_checksum)
    );
    assert!(!base.join("bad-checksum").exists());
    assert_no_cache_pointer(&home, &release_tag(), host.id);
    assert_no_partial_files(&home);

    drop(server);
    let corrupt_home = base.join("corrupt-home");
    let mut corrupt = HashMap::new();
    corrupt.insert(
        host.archive.to_string(),
        b"this is not a tar.gz archive".to_vec(),
    );
    let server = MockReleaseServer::start(&release_tag(), corrupt, MockOptions::default());
    let corrupt_result = morrow(
        &project,
        &corrupt_home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "hello.morrow",
            "-o",
            base.join("corrupt-archive").to_str().unwrap(),
        ],
    );
    assert_eq!(corrupt_result.status.code(), Some(1));
    let message = stderr(&corrupt_result);
    assert!(message.contains("invalid runtime archive"), "{message}");
    assert!(!base.join("corrupt-archive").exists());
    assert_no_cache_pointer(&corrupt_home, &release_tag(), host.id);
    assert_no_partial_files(&corrupt_home);
    drop(server);

    // A later good archive succeeds in the same home: the failed download was
    // not cached as valid.
    let mut good = HashMap::new();
    good.insert(host.archive.to_string(), host_archive());
    let server = MockReleaseServer::start(&release_tag(), good, MockOptions::default());
    let recovered = morrow(
        &project,
        &corrupt_home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "hello.morrow",
            "-o",
            base.join("recovered").to_str().unwrap(),
        ],
    );
    ok(&recovered, "build after failed downloads");
    let run = Command::new(base.join("recovered")).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");
    let _ = std::fs::remove_dir_all(base);
}

fn assert_no_cache_pointer(home: &Path, tag: &str, target: &str) {
    let pointer = home
        .join("cache/runtimes")
        .join(tag)
        .join(target)
        .join("current.json");
    assert!(
        !pointer.exists(),
        "unexpected cache pointer {}",
        pointer.display()
    );
}

fn assert_no_partial_files(home: &Path) {
    let mut files = Vec::new();
    collect_all_files(&home, &mut files);
    for path in files {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        assert!(
            !name.ends_with(".part") && !name.starts_with(".staging-"),
            "left partial download/extraction behind: {}",
            path.display()
        );
    }
}

fn collect_all_files(directory: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn partial_failure_reports_individual_targets_and_continues() {
    let base = temp_dir("partial");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let host = host_target();
    let foreign = other_targets();
    let present = foreign[0];
    let missing = foreign[1];
    let side_effect = base.join("FOREIGN_EXECUTED");
    let mut archives = HashMap::new();
    archives.insert(host.archive.to_string(), host_archive());
    archives.insert(
        present.archive.to_string(),
        archive_for_target(present, &fake_runtime_bytes(Some(&side_effect))),
    );
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let out = base.join("out");
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "--target",
            present.id,
            "--target",
            missing.id,
            "-o",
            out.to_str().unwrap(),
            "hello.morrow",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    let errors = stderr(&output);
    assert!(
        text.contains(&format!("built fused executable for {}", host.id)),
        "{text}"
    );
    assert!(
        text.contains(&format!("built fused executable for {}", present.id)),
        "{text}"
    );
    assert!(
        !text.contains(&format!("built fused executable for {}", missing.id)),
        "{text}"
    );
    assert!(
        errors.contains(&format!("target {}", missing.id)),
        "{errors}"
    );
    assert!(errors.contains("has no runtime asset"), "{errors}");
    assert!(errors.contains("1 of 3 targets failed"), "{errors}");
    assert!(output_name(&out, host, "hello").is_file());
    assert!(output_name(&out, present, "hello").is_file());
    assert!(!output_name(&out, missing, "hello").exists());
    assert_no_side_effect(&side_effect);
    let present_bytes = std::fs::read(output_name(&out, present, "hello")).unwrap();
    let payload = morrow_bytecode::embedded_payload(&present_bytes)
        .expect("partial success output has payload");
    assert!(morrow_bytecode::decode(payload).is_ok());
    let run = Command::new(output_name(&out, host, "hello"))
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");
    let requests = server.requests();
    assert!(
        requests.iter().all(|path| !path.ends_with(missing.archive)),
        "{requests:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn unsupported_targets_fail_before_network_or_compilation_and_target_listing_shows_runtimes() {
    let base = temp_dir("unsupported");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let server = MockReleaseServer::start(
        &release_tag(),
        default_archives(None),
        MockOptions::default(),
    );
    let unsupported = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            "windows-aarch64",
            "hello.morrow",
        ],
    );
    assert_eq!(unsupported.status.code(), Some(2));
    let message = stderr(&unsupported);
    assert!(message.contains("windows-aarch64"), "{message}");
    assert!(message.contains("supported targets"), "{message}");
    assert!(message.contains("linux-x86_64"), "{message}");
    assert!(message.contains("macos-aarch64"), "{message}");
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!project.join("dist").exists());

    // Target validation happens before source loading, type checking or
    // downloading: even a missing source reports the target error first.
    let unsupported_early = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            "windows-aarch64",
            "does-not-exist.morrow",
        ],
    );
    assert_eq!(unsupported_early.status.code(), Some(2));
    assert!(
        stderr(&unsupported_early).contains("windows-aarch64"),
        "{}",
        stderr(&unsupported_early)
    );
    assert!(
        !stderr(&unsupported_early).contains("does-not-exist"),
        "{}",
        stderr(&unsupported_early)
    );
    assert!(server.requests().is_empty(), "{:?}", server.requests());

    let mixed = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "--target",
            "bogus-target",
            "hello.morrow",
        ],
    );
    assert_eq!(mixed.status.code(), Some(2));
    assert!(
        stderr(&mixed).contains("bogus-target"),
        "{}",
        stderr(&mixed)
    );
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!project.join("dist").exists());

    let help = morrow(&project, &home, None, &["help"]);
    let help_text = ok(&help, "help");
    assert!(help_text.contains("--target all"), "{help_text}");
    assert!(help_text.contains("--no-download"), "{help_text}");
    assert!(help_text.contains("linux-x86_64"), "{help_text}");
    let list = morrow(&project, &home, None, &["target", "list"]);
    let list_text = ok(&list, "target list");
    for target in runtime::runtime_targets() {
        assert!(list_text.contains(target.id), "{list_text}");
        assert!(list_text.contains(target.archive), "{list_text}");
    }
    let show = morrow(&project, &home, None, &["target", "show", "windows-x86_64"]);
    let show_text = ok(&show, "target show");
    assert!(show_text.contains("MorrowVM runtime target"), "{show_text}");
    assert!(
        show_text.contains("morrowvm-windows-x86_64.zip"),
        "{show_text}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn malicious_runtime_archive_path_traversal_is_rejected() {
    let base = temp_dir("malicious");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let host = host_target();
    let root = format!("morrowvm-{}-{}", host.platform, host.arch);
    let executable = format!("{root}/{}", host.executable);
    let malicious = tar_gz(&[
        ("../escaped.txt", b"escape attempt".as_slice(), 0o644),
        (&executable, b"MORROW-FUSE-IDLE\0fake".as_slice(), 0o755),
    ]);
    let mut archives = HashMap::new();
    archives.insert(host.archive.to_string(), malicious);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host.id,
            "hello.morrow",
            "-o",
            base.join("evil").to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("parent-directory") || stderr(&output).contains("escapes"),
        "{}",
        stderr(&output)
    );
    assert!(!base.join("evil").exists());
    let mut files = Vec::new();
    collect_all_files(&base, &mut files);
    assert!(
        files
            .iter()
            .all(|path| path.file_name().and_then(|name| name.to_str()) != Some("escaped.txt")),
        "path traversal wrote outside the staging directory: {files:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(unix)]
#[test]
fn pure_fused_build_never_invokes_a_c_compiler() {
    use std::os::unix::fs::PermissionsExt;

    let base = temp_dir("no-cc");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let marker = base.join("CC_INVOKED");
    let fake_bin = base.join("fake-bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    for compiler in ["cc", "gcc", "clang"] {
        let path = fake_bin.join(compiler);
        write(
            &path,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 97\n",
                marker.display()
            ),
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut archives = HashMap::new();
    archives.insert(host_target().archive.to_string(), host_archive());
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let output_path = base.join("pure-fused");
    let output = Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args([
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            output_path.to_str().unwrap(),
        ])
        .current_dir(&project)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .env("MORROW_RUNTIME_TAG", release_tag())
        .env("MORROW_RELEASE_API_BASE", server.base_url())
        .env("PATH", &fake_bin)
        .env_remove("MORROW_OFFLINE")
        .env_remove("MORROW_NO_DOWNLOAD")
        .env_remove("MORROW_RUNTIME_METADATA")
        .output()
        .expect("run morrow with fake compiler PATH");
    ok(&output, "pure fused build without C compiler");
    assert!(
        !marker.exists(),
        "pure-Morrow fused build invoked a C compiler"
    );
    let run = Command::new(&output_path).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello fused world\n");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn multi_file_project_assets_and_manifest_name_work_in_target_build() {
    let base = temp_dir("project");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"AssetApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(
        &project.join("src/helper.morrow"),
        "package app.text\n\npub fn message() -> Text = \"module ok\"\n",
    );
    write(
        &project.join("src/main.morrow"),
        "package app\n\nimport app.text.message\n\nfn main(assets: Assets) throws IOError {\n    print(message())\n    let text = assets.readText(\"note.txt\")?\n    print(text.trim())\n}\n",
    );
    write(&project.join("note.txt"), "asset ok\n");
    let mut archives = HashMap::new();
    archives.insert(host_target().archive.to_string(), host_archive());
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "--asset",
            "note.txt",
            "src/main.morrow",
        ],
    );
    let text = ok(&output, "multi-file target build");
    assert!(text.contains("MorrowVM runtime"), "{text}");
    let executable = output_name(&project.join("dist"), host_target(), "AssetApp");
    assert!(executable.is_file(), "missing {}", executable.display());
    let run = Command::new(&executable).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "module ok\nasset ok\n");

    let bytes = std::fs::read(&executable).unwrap();
    let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded payload");
    let decoded = morrow_bytecode::decode(payload).expect("decode payload");
    assert!(decoded
        .assets
        .iter()
        .any(|asset| asset.name == "note.txt" && asset.bytes == b"asset ok\n"));
    assert!(!decoded.modules.is_empty(), "expected bytecode modules");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn target_fused_output_reports_corruption_and_lost_payload() {
    let base = temp_dir("payload-integrity");
    let home = base.join("home");
    let project = base.join("app");
    write_hello(&project);
    let mut archives = HashMap::new();
    archives.insert(host_target().archive.to_string(), host_archive());
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let output_path = base.join("app-fused");
    let output = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused",
            "--target",
            host_target().id,
            "hello.morrow",
            "-o",
            output_path.to_str().unwrap(),
        ],
    );
    ok(&output, "fused target build");
    let bytes = std::fs::read(&output_path).unwrap();

    let corrupt_path = base.join("corrupt");
    let mut corrupt = bytes.clone();
    let payload_byte = corrupt.len() - morrow_bytecode::FUSED_FOOTER_LEN - 1;
    corrupt[payload_byte] ^= 0xff;
    std::fs::write(&corrupt_path, corrupt).unwrap();
    make_executable(&corrupt_path);
    let failed = Command::new(&corrupt_path).output().unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert!(stderr(&failed).contains("corrupt"), "{}", stderr(&failed));

    let truncated_path = base.join("truncated");
    let mut truncated = bytes.clone();
    let footer = truncated.len() - morrow_bytecode::FUSED_FOOTER_LEN;
    let base_len =
        u64::from_le_bytes(truncated[footer + 16..footer + 24].try_into().unwrap()) as usize;
    truncated.truncate(base_len);
    std::fs::write(&truncated_path, truncated).unwrap();
    make_executable(&truncated_path);
    let failed = Command::new(&truncated_path).output().unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        stderr(&failed).contains("no Morrow payload") || stderr(&failed).contains("corrupt"),
        "{}",
        stderr(&failed)
    );
    assert!(!stdout(&failed).contains("usage"));
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

fn copy_tree(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create copied directory");
    for entry in std::fs::read_dir(source).expect("read source directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        let target = destination.join(entry.file_name());
        if path.is_dir() {
            // Do not copy stale native build output; build.sh rebuilds it.
            if entry.file_name() == "native" {
                continue;
            }
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy fixture file");
        }
    }
}

fn c_compiler_available() -> bool {
    Command::new("cc")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(all(unix, target_os = "linux"))]
#[test]
fn c_library_static_link_failure_falls_back_to_shared_library_with_soname_alias() {
    if !c_compiler_available() {
        return;
    }
    let base = temp_dir("c-fallback");
    let home = base.join("home");
    let library = base.join("fallback-lib");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"fallback\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("headers/fallback.h"),
        "#ifndef FALLBACK_H\n#define FALLBACK_H\nint SampleValue(void);\n#endif\n",
    );
    let c_source = base.join("fallback.c");
    write(&c_source, "int SampleValue(void) { return 42; }\n");
    let native = library.join("native/linux-x86_64");
    std::fs::create_dir_all(&native).unwrap();
    let shared = native.join("libfallback.so.6.2.0");
    let compiled = Command::new("cc")
        .args(["-shared", "-fPIC", "-Wl,-soname,libfallback.so.620", "-o"])
        .arg(&shared)
        .arg(&c_source)
        .output()
        .expect("compile shared library fixture");
    assert!(
        compiled.status.success(),
        "shared fixture compile failed: {}",
        stderr(&compiled)
    );
    // The preferred static archive is deliberately invalid so linking retries
    // with the packaged shared library.
    write(&native.join("libfallback.a"), b"not a valid archive");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"FallbackApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nfallback = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        "use fallback\n\nfn main() {\n    print(SampleValue())\n}\n",
    );
    let target = host_target();
    let output = morrow(
        &project,
        &home,
        None,
        &["build", "--fused", "--target", target.id, "src/main.morrow"],
    );
    ok(&output, "shared-library fallback build");
    let executable = output_name(&project.join("dist"), target, "FallbackApp");
    let output_dir = executable.parent().unwrap();
    assert!(output_dir.join("libfallback.so.6.2.0").is_file());
    assert!(
        output_dir.join("libfallback.so.620").is_file(),
        "SONAME alias was not copied beside the executable"
    );
    let run = Command::new(&executable).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "42\n");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn native_build_and_c_library_modes_do_not_leak_host_libraries_or_replace_compilers() {
    let base = temp_dir("native");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("hello.morrow"),
        "fn main() {\n    print(\"native ok\")\n}\n",
    );

    // Native builds and missing cross-compiler diagnostics still work.
    let native = morrow(
        &project,
        &home,
        None,
        &[
            "build",
            "hello.morrow",
            "-o",
            base.join("native-hello").to_str().unwrap(),
        ],
    );
    if !c_compiler_available() {
        assert_eq!(native.status.code(), Some(1));
        assert!(
            stderr(&native).contains("no C compiler found"),
            "{}",
            stderr(&native)
        );
    } else {
        ok(&native, "native build");
        let run = Command::new(base.join("native-hello")).output().unwrap();
        assert!(run.status.success(), "{}", stderr(&run));
        assert_eq!(stdout(&run), "native ok\n");
    }
    let missing_cross = morrow(
        &project,
        &home,
        None,
        &[
            "build",
            "--target",
            "aarch64-linux-gnu",
            "--cc",
            "/nonexistent/morrow-cross-cc",
            "hello.morrow",
            "-o",
            base.join("cross-hello").to_str().unwrap(),
        ],
    );
    assert_eq!(missing_cross.status.code(), Some(1));
    assert!(
        stderr(&missing_cross).contains("no C compiler found for target"),
        "{}",
        stderr(&missing_cross)
    );
    assert!(
        stderr(&missing_cross).contains("--cc"),
        "{}",
        stderr(&missing_cross)
    );
    assert!(!base.join("cross-hello").exists());

    // A C-library project keeps using the native path where supported.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    // Build a fresh copy of the example C library so the test does not depend
    // on the gitignored native build output being present in the checkout.
    let c_library = base.join("morrowmath-source");
    copy_tree(&repo.join("examples/c-library"), &c_library);
    if c_compiler_available() {
        let build = Command::new("sh")
            .arg(c_library.join("build.sh"))
            .current_dir(&c_library)
            .output()
            .expect("run morrowmath build.sh");
        assert!(
            build.status.success(),
            "morrowmath build.sh failed:\n{}\n{}",
            stdout(&build),
            stderr(&build)
        );
    }
    let c_project = base.join("c-app");
    write(
        &c_project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"capp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nmorrowmath = {{ path = \"{}\" }}\n",
            c_library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &c_project.join("src/main.morrow"),
        "use morrowmath\n\nfn main() {\n    print(morrow_mul(6, 7))\n}\n",
    );
    let host_fallback = morrow(
        &c_project,
        &home,
        None,
        &[
            "build",
            "--fused",
            "src/main.morrow",
            "-o",
            base.join("c-host").to_str().unwrap(),
        ],
    );
    if !c_compiler_available() {
        assert_eq!(
            host_fallback.status.code(),
            Some(1),
            "{}",
            stderr(&host_fallback)
        );
    } else {
        let text = ok(&host_fallback, "C-library host fallback build");
        let run = Command::new(base.join("c-host")).output().unwrap();
        assert!(run.status.success(), "{}", stderr(&run));
        assert_eq!(stdout(&run), "42\n");
        let _ = text;

        // With an explicit host runtime target, the C library still uses the
        // native backend and reports that it is not VM-fused.
        let host_target_result = morrow(
            &c_project,
            &home,
            None,
            &[
                "build",
                "--fused",
                "--target",
                host_target().id,
                "src/main.morrow",
            ],
        );
        let text = ok(&host_target_result, "C-library host target build");
        assert!(text.contains("C-library application"), "{text}");
        assert!(text.contains("not VM-fused"), "{text}");
        let output_path = output_name(&c_project.join("dist"), host_target(), "capp");
        assert!(output_path.is_file(), "missing {}", output_path.display());
        let native_bytes = std::fs::read(&output_path).unwrap();
        assert!(morrow_bytecode::embedded_payload(&native_bytes).is_none());
        let run = Command::new(&output_path).output().unwrap();
        assert!(run.status.success(), "{}", stderr(&run));
        assert_eq!(stdout(&run), "42\n");
    }

    // A foreign target without packaged target libraries must fail clearly,
    // never link the host archive and never silently build a host executable.
    let foreign = other_targets()[0];
    let foreign_result = morrow(
        &c_project,
        &home,
        None,
        &[
            "build",
            "--fused",
            "--target",
            foreign.id,
            "src/main.morrow",
        ],
    );
    assert_eq!(foreign_result.status.code(), Some(1));
    let message = stderr(&foreign_result);
    assert!(
        message.contains("no native libraries for target"),
        "{message}"
    );
    assert!(message.contains(foreign.id), "{message}");
    assert!(message.contains("native/"), "{message}");
    assert!(!output_name(&c_project.join("dist"), foreign, "capp").exists());
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(unix)]
#[test]
fn c_library_cross_targets_select_target_packaged_libraries_and_cross_compilers() {
    use std::os::unix::fs::PermissionsExt;

    let base = temp_dir("c-cross");
    let home = base.join("home");
    let library = base.join("sample-lib");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"sample\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("headers/sample.h"),
        "#ifndef SAMPLE_H\n#define SAMPLE_H\nint SampleValue(void);\n#endif\n",
    );
    let targets = [
        ("linux-x86_64", "x86_64-linux-gnu", "linux-x86_64"),
        ("linux-aarch64", "aarch64-linux-gnu", "linux-aarch64"),
        ("macos-x86_64", "x86_64-macos", "macos-x86_64"),
        ("macos-aarch64", "aarch64-macos", "macos-aarch64"),
        (
            "windows-x86_64",
            "x86_64-windows-gnu",
            "windows-x86_64-mingw",
        ),
    ];
    for (_, _, platform) in targets {
        write(
            &library.join("native").join(platform).join("libsample.a"),
            format!("PACKAGED-{platform}"),
        );
    }
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"CrossApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nsample = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        "use sample\n\nfn main() {\n    print(SampleValue())\n}\n",
    );
    let fake_bin = base.join("fake-cc");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let log = base.join("compiler.log");
    let mut env_pairs: Vec<(String, String)> = Vec::new();
    for (runtime_id, native_name, _) in targets {
        let script = fake_bin.join(format!("cc-{native_name}"));
        write(
            &script,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'fake cross compiler'; exit 0; fi\nout=''\nlib=''\nprev=''\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then out=\"$arg\"; fi\n  case \"$arg\" in */lib/*) lib=\"$arg\" ;; esac\n  prev=\"$arg\"\ndone\n[ -n \"$out\" ] || exit 98\n[ -f \"$lib\" ] || exit 99\ncontent=$(cat \"$lib\")\nprintf '%s:%s\\n' '{native_name}' \"$content\" >> '{}'\nprintf 'FAKE:%s' '{runtime_id}' > \"$out\"\n",
                log.display()
            ),
        );
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env_name = format!(
            "MORROW_CC_{}",
            native_name.to_uppercase().replace(['-', '.'], "_")
        );
        env_pairs.push((env_name, script.display().to_string()));
    }
    let env_refs: Vec<(&str, &str)> = env_pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let output = morrow_with_env(
        &project,
        &home,
        None,
        &["build", "--fused", "--target", "all", "src/main.morrow"],
        &env_refs,
    );
    let text = ok(&output, "C-library all-target build");
    assert_eq!(
        text.matches("C-library application: standalone native executable, not VM-fused")
            .count(),
        targets.len(),
        "{text}"
    );
    let dist = project.join("dist");
    for (runtime_id, native_name, platform) in targets {
        let target = runtime::resolve_runtime_target(runtime_id).unwrap();
        let path = output_name(&dist, target, "CrossApp");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            format!("FAKE:{runtime_id}").as_bytes(),
            "{runtime_id}"
        );
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .lines()
                .any(|line| line == format!("{native_name}:PACKAGED-{platform}")),
            "{runtime_id} did not use native/{platform}/libsample.a"
        );
    }
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.lines().count(), targets.len(), "{text}");
    assert!(
        !text.contains("macos-aarch64:PACKAGED-macos-x86_64"),
        "macOS targets reused the wrong packaged library: {text}"
    );

    // A packaged .mpk dependency keeps every platform directory and selects
    // the target library in the same way as a directory dependency.
    let package_path = base.join("sample-1.0.0.mpk");
    let packaged = morrow(
        &project,
        &home,
        None,
        &[
            "package",
            library.to_str().unwrap(),
            "-o",
            package_path.to_str().unwrap(),
        ],
    );
    ok(&packaged, "package multi-platform C library");
    assert!(package_path.is_file());
    let packaged_project = base.join("packaged-app");
    write(
        &packaged_project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"PackagedApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nsample = {{ path = \"{}\" }}\n",
            package_path.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &packaged_project.join("src/main.morrow"),
        "use sample\n\nfn main() {\n    print(SampleValue())\n}\n",
    );
    let windows_only: Vec<(&str, &str)> = env_refs
        .iter()
        .filter(|(key, _)| *key == "MORROW_CC_X86_64_WINDOWS_GNU")
        .copied()
        .collect();
    let packaged_output = morrow_with_env(
        &packaged_project,
        &home,
        None,
        &[
            "build",
            "--fused",
            "--target",
            "windows-x86_64",
            "src/main.morrow",
        ],
        &windows_only,
    );
    let packaged_text = ok(&packaged_output, "packaged C-library target build");
    assert!(packaged_text.contains("not VM-fused"), "{packaged_text}");
    let windows = runtime::resolve_runtime_target("windows-x86_64").unwrap();
    let output = output_name(&packaged_project.join("dist"), windows, "PackagedApp");
    assert_eq!(std::fs::read(&output).unwrap(), b"FAKE:windows-x86_64");
    let log_text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(log_text.lines().count(), targets.len() + 1, "{log_text}");
    assert!(
        log_text.ends_with("x86_64-windows-gnu:PACKAGED-windows-x86_64-mingw\n"),
        "{log_text}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(all(unix, target_os = "linux"))]
#[test]
fn vm_fused_c_library_builds_without_compiler_and_runs_standalone_with_assets() {
    use std::os::unix::fs::PermissionsExt;

    if !c_compiler_available() {
        return;
    }
    let base = temp_dir("c-vm");
    let home = base.join("home");
    let library = base.join("testvmlib");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"testvmlib\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("headers/testvmlib.h"),
        "#ifndef TESTVMLIB_H\n#define TESTVMLIB_H\n#include <stdint.h>\n#include <stddef.h>\nint64_t add_values(int64_t a, int64_t b);\nint square(int x);\ndouble scale(double x, float f);\nconst char *greet(const char *name);\nint64_t sum_list(const int64_t *values, size_t count);\nint64_t file_size(const char *path);\nint64_t many_args(int64_t a, int64_t b, double c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h, int64_t i, double j, int64_t k);\n#endif\n",
    );
    let c_source = base.join("testvmlib.c");
    write(
        &c_source,
        r#"#include "testvmlib.h"
#include <stdio.h>
#include <string.h>
int64_t add_values(int64_t a, int64_t b) { return a + b; }
int square(int x) { return x * x; }
double scale(double x, float f) { return x + (double)f; }
const char *greet(const char *name) {
    static char buffer[256];
    snprintf(buffer, sizeof(buffer), "hello %s", name);
    return buffer;
}
int64_t sum_list(const int64_t *values, size_t count) {
    int64_t total = 0;
    for (size_t index = 0; index < count; index += 1) total += values[index];
    return total;
}
int64_t file_size(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file) return -1;
    fseek(file, 0, SEEK_END);
    long size = ftell(file);
    fclose(file);
    return (int64_t)size;
}
int64_t many_args(int64_t a, int64_t b, double c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h, int64_t i, double j, int64_t k) {
    return a + b + d + e + f + g + h + i + k + (int64_t)(c + j);
}
"#,
    );
    let native_dir = library.join("native/linux-x86_64");
    std::fs::create_dir_all(&native_dir).unwrap();
    let compiled = Command::new("cc")
        .args(["-shared", "-fPIC", "-I"])
        .arg(library.join("headers"))
        .arg("-o")
        .arg(native_dir.join("libtestvmlib.so"))
        .arg(&c_source)
        .output()
        .expect("compile shared library fixture");
    assert!(
        compiled.status.success(),
        "shared fixture compile failed: {}",
        stderr(&compiled)
    );
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"CApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\ntestvmlib = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        r#"use testvmlib

fn main(assets: Assets) throws IOError {
    print(add_values(20, 22))
    print(square(7))
    print(scale(1.5, 2.25) > 3.7)
    print(greet("VM"))
    print(sum_list([1, 2, 3, 4], 4))
    print(many_args(1, 2, 0.5, 3, 4, 5, 6, 7, 8, 0.25, 9))
    print(file_size("note.txt") > 0)
    let text = assets.readText("note.txt")?
    print(text.trim())
}
"#,
    );
    write(&base.join("note.txt"), "embedded asset works\n");

    let trap = base.join("cc-trap.sh");
    write(
        &trap,
        format!(
            "#!/bin/sh\nprintf invoked > '{}'\nexit 99\n",
            base.join("COMPILER_INVOKED").display()
        ),
    );
    let mut permissions = std::fs::metadata(&trap).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&trap, permissions).unwrap();
    let trap_text = trap.display().to_string();
    let trap_path = format!("{}:/usr/bin:/bin", base.display());

    let side_effect = base.join("FOREIGN_EXECUTED");
    let archives = default_archives(Some(&side_effect));
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let sanitized = morrow_with_env(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "--asset",
            base.join("note.txt").to_str().unwrap(),
            "src/main.morrow",
        ],
        &[
            ("CC", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_GNU", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_MUSL", trap_text.as_str()),
            ("MORROW_CC_AARCH64_LINUX_GNU", trap_text.as_str()),
            ("MORROW_CC_X86_64_WINDOWS_GNU", trap_text.as_str()),
            ("MORROW_CC_AARCH64_MACOS", trap_text.as_str()),
            ("MORROW_CC_X86_64_MACOS", trap_text.as_str()),
            ("PATH", trap_path.as_str()),
        ],
    );
    let text = ok(&sanitized, "VM-fused C-library build");
    assert!(text.contains("built VM-fused executable for"), "{text}");
    assert!(text.contains("prebuilt MorrowVM runtime"), "{text}");
    assert!(text.contains("embedded MPK payload"), "{text}");
    assert!(text.contains("no native compiler was used"), "{text}");
    assert!(!base.join("COMPILER_INVOKED").exists());
    assert_no_side_effect(&side_effect);

    let built = output_name(&project.join("dist"), host_target(), "CApp");
    assert!(built.is_file(), "missing {}", built.display());
    let bytes = std::fs::read(&built).unwrap();
    let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
    let module = morrow_bytecode::decode(payload).expect("decode payload");
    assert!(
        module
            .assets
            .iter()
            .any(|asset| asset.name == "__morrow_native/manifest.json"),
        "native manifest asset missing"
    );
    assert!(
        module
            .assets
            .iter()
            .any(|asset| asset.name == "__morrow_native/lib/libtestvmlib.so"),
        "native library asset missing"
    );
    assert!(module.assets.iter().any(|asset| asset.name == "note.txt"));

    // Move the executable away from the project and delete the project: the
    // executable must still find its embedded MPK, native library and asset.
    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("CApp");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let child_tmp = base.join("child-tmp");
    std::fs::create_dir_all(&child_tmp).unwrap();
    let run = Command::new(&moved)
        .env("TMPDIR", &child_tmp)
        .output()
        .expect("run moved VM-fused app");
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(
        stdout(&run),
        "42\n49\ntrue\nhello VM\n10\n45\ntrue\nembedded asset works\n"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&child_tmp).unwrap().flatten().collect();
    assert!(
        leftovers.is_empty(),
        "temporary extraction dir was not cleaned: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn vm_fused_pure_app_all_targets_assets_release_cache_and_no_compiler() {
    let base = temp_dir("vm-pure");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"VmPure\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(
        &project.join("src/main.morrow"),
        r#"fn main(assets: Assets) throws IOError {
    let text = assets.readText("greeting.txt")?
    print(text.trim())
    print("vm fusion ok")
}
"#,
    );
    write(&base.join("greeting.txt"), "hello vm fusion\n");
    let trap = base.join("compiler-trap.sh");
    write(
        &trap,
        format!(
            "#!/bin/sh\nprintf invoked > '{}'\nexit 99\n",
            base.join("COMPILER_INVOKED").display()
        ),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&trap).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&trap, permissions).unwrap();
    }
    let trap_text = trap.display().to_string();
    let trap_path = format!("{}:/usr/bin:/bin", base.display());
    let side_effect = base.join("FOREIGN_EXECUTED");
    let archives = default_archives(Some(&side_effect));
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let out = base.join("out");
    let build = morrow_with_env(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--release",
            "--target",
            "all",
            "--asset",
            base.join("greeting.txt").to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "src/main.morrow",
        ],
        &[
            ("CC", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_GNU", trap_text.as_str()),
            ("PATH", trap_path.as_str()),
        ],
    );
    let text = ok(&build, "pure VM-fused all-target build");
    for target in runtime::runtime_targets() {
        assert!(
            text.contains(&format!("built VM-fused executable for {}", target.id)),
            "{text}"
        );
        let output_path = output_name(&out, target, "VmPure");
        assert!(output_path.is_file(), "missing {}", output_path.display());
        let bytes = std::fs::read(&output_path).unwrap();
        let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
        let module = morrow_bytecode::decode(payload).expect("decode payload");
        assert_eq!(module.source_name, "src/main.morrow");
        assert!(module
            .assets
            .iter()
            .any(|asset| asset.name == "greeting.txt"));
        assert!(
            !bytes
                .windows(b"MORROW-FUSE-IDLE".len())
                .any(|window| window == b"MORROW-FUSE-IDLE"),
            "fused runtime copy must have its marker rewritten"
        );
    }
    assert!(text.contains("prebuilt MorrowVM runtime"), "{text}");
    assert!(text.contains("embedded MPK payload"), "{text}");
    assert!(text.contains("no native compiler was used"), "{text}");
    assert!(!base.join("COMPILER_INVOKED").exists());
    assert_no_side_effect(&side_effect);

    let host_built = output_name(&out, host_target(), "VmPure");
    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("VmPure");
    std::fs::copy(&host_built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = Command::new(&moved).output().expect("run moved pure app");
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "hello vm fusion\nvm fusion ok\n");

    // Offline rebuild from the runtime cache succeeds without the server.
    let project = base.join("app2");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"VmPure\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(
        &project.join("src/main.morrow"),
        "fn main() {\n    print(\"offline vm fusion\")\n}\n",
    );
    let offline = morrow_with_env(
        &project,
        &home,
        None,
        &[
            "build",
            "--fused-vm",
            "--offline",
            "--target",
            host_target().id,
            "-o",
            base.join("offline").to_str().unwrap(),
            "src/main.morrow",
        ],
        &[("CC", trap_text.as_str()), ("PATH", trap_path.as_str())],
    );
    ok(&offline, "offline cached VM-fused build");
    let run = Command::new(base.join("offline")).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "offline vm fusion\n");

    // Offline with an empty cache fails clearly.
    let empty_home = base.join("empty-home");
    let missing = morrow_with_env(
        &project,
        &empty_home,
        None,
        &[
            "build",
            "--fused-vm",
            "--offline",
            "--target",
            host_target().id,
            "-o",
            base.join("missing-offline").to_str().unwrap(),
            "src/main.morrow",
        ],
        &[("CC", trap_text.as_str()), ("PATH", trap_path.as_str())],
    );
    assert_eq!(missing.status.code(), Some(1));
    let message = stderr(&missing);
    assert!(message.contains("offline build"), "{message}");
    assert!(
        message.contains("no valid cached MorrowVM runtime"),
        "{message}"
    );
    assert!(!base.join("missing-offline").exists());

    // --no-download makes no release requests for a missing runtime.
    server.requests.lock().unwrap().clear();
    let no_download = morrow_with_env(
        &project,
        &empty_home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--no-download",
            "--target",
            host_target().id,
            "-o",
            base.join("missing-no-download").to_str().unwrap(),
            "src/main.morrow",
        ],
        &[("CC", trap_text.as_str()), ("PATH", trap_path.as_str())],
    );
    assert_eq!(no_download.status.code(), Some(1));
    assert!(
        stderr(&no_download).contains("automatic downloads are disabled"),
        "{}",
        stderr(&no_download)
    );
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!base.join("missing-no-download").exists());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn vm_fused_rejects_runtime_without_vm_fusion_marker_and_missing_shared_library() {
    let base = temp_dir("vm-errors");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("main.morrow"),
        "fn main() {\n    print(\"hello\")\n}\n",
    );
    // Runtime with only the old fused-host marker: --fused accepts this shape,
    // but --fused-vm must reject it as too old.
    let host = host_target();
    let root = format!("morrowvm-{}-{}", host.platform, host.arch);
    let executable = format!("{root}/{}", host.executable);
    let mut bytes = b"\x7fELF\x02\x01\x01\0".to_vec();
    bytes.extend_from_slice(b"MORROW-FUSE-IDLE\0old-runtime");
    let mut archives = HashMap::new();
    archives.insert(
        host.archive.to_string(),
        tar_gz(&[(&executable, &bytes, 0o755)]),
    );
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let rejected = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host.id,
            "main.morrow",
            "-o",
            base.join("old-runtime").to_str().unwrap(),
        ],
    );
    assert_eq!(rejected.status.code(), Some(1));
    let message = stderr(&rejected);
    assert!(
        message.contains("VM-fusion marker") && message.contains("v0.6.2"),
        "{message}"
    );
    assert!(!base.join("old-runtime").exists());

    // C library with only a static archive: --fused-vm reports the missing
    // shared library instead of falling back to native compilation.
    #[cfg(all(unix, target_os = "linux"))]
    {
        let library = base.join("staticlib");
        write(
            &library.join("morrow.toml"),
            "[package]\nname = \"staticlib\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
        );
        write(
            &library.join("headers/staticlib.h"),
            "int static_value(void);\n",
        );
        write(
            &library.join("native/linux-x86_64/libstaticlib.a"),
            b"!<arch>\nfake static archive",
        );
        let app = base.join("static-app");
        write(
            &app.join("morrow.toml"),
            &format!(
                "[package]\nname = \"StaticApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nstaticlib = {{ path = \"{}\" }}\n",
                library.display().to_string().replace('\\', "/")
            ),
        );
        write(
            &app.join("src/main.morrow"),
            "use staticlib\n\nfn main() {\n    print(static_value())\n}\n",
        );
        let static_result = morrow(
            &app,
            &home,
            Some(&server),
            &[
                "build",
                "--fused-vm",
                "--target",
                host.id,
                "src/main.morrow",
            ],
        );
        assert_eq!(static_result.status.code(), Some(1));
        let message = stderr(&static_result);
        assert!(message.contains("no prebuilt shared library"), "{message}");
        assert!(message.contains("linux-x86_64"), "{message}");
        assert!(message.contains("native/linux-x86_64/"), "{message}");
        assert!(!output_name(&app.join("dist"), host, "StaticApp").exists());
    }
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(all(unix, target_os = "linux"))]
#[test]
fn vm_fused_c_library_assembles_all_targets_with_target_shared_libraries() {
    use std::os::unix::fs::PermissionsExt;

    if !c_compiler_available() {
        return;
    }
    let base = temp_dir("c-vm-cross");
    let home = base.join("home");
    let library = base.join("vmlib");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"vmlib\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("headers/vmlib.h"),
        "int lib_value(void);\nconst char *lib_version(void);\n",
    );
    let c_source = base.join("vmlib.c");
    write(
        &c_source,
        "#include \"vmlib.h\"\nint lib_value(void) { return 42; }\nconst char *lib_version(void) { return \"vmlib 1\"; }\n",
    );
    let native = library.join("native");
    for dir in [
        "linux-x86_64",
        "linux-aarch64",
        "macos-x86_64",
        "macos-aarch64",
        "windows-x86_64",
    ] {
        std::fs::create_dir_all(native.join(dir)).unwrap();
    }
    let compiled = Command::new("cc")
        .args(["-shared", "-fPIC", "-I"])
        .arg(library.join("headers"))
        .arg("-o")
        .arg(native.join("linux-x86_64/libvmlib.so"))
        .arg(&c_source)
        .output()
        .expect("compile host shared library fixture");
    assert!(
        compiled.status.success(),
        "shared fixture compile failed: {}",
        stderr(&compiled)
    );
    let linux_arm = b"LINUX-AARCH64-LIBVMLIB".to_vec();
    let mac_x86 = b"MACOS-X86_64-LIBVMLIB".to_vec();
    let mac_arm = b"MACOS-AARCH64-LIBVMLIB".to_vec();
    let windows = b"WINDOWS-X86_64-VMLIB".to_vec();
    write(&native.join("linux-aarch64/libvmlib.so"), &linux_arm);
    write(&native.join("macos-x86_64/libvmlib.dylib"), &mac_x86);
    write(&native.join("macos-aarch64/libvmlib.dylib"), &mac_arm);
    write(&native.join("windows-x86_64/vmlib.dll"), &windows);

    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"VmCLib\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nvmlib = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        "use vmlib\n\nfn main() {\n    print(lib_value())\n    print(lib_version())\n}\n",
    );
    let trap = base.join("compiler-trap.sh");
    write(
        &trap,
        format!(
            "#!/bin/sh\nprintf invoked > '{}'\nexit 99\n",
            base.join("COMPILER_INVOKED").display()
        ),
    );
    let mut permissions = std::fs::metadata(&trap).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&trap, permissions).unwrap();
    let trap_text = trap.display().to_string();
    let trap_path = format!("{}:/usr/bin:/bin", base.display());
    let side_effect = base.join("FOREIGN_EXECUTED");
    let archives = default_archives(Some(&side_effect));
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let out = base.join("out");
    let build = morrow_with_env(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            "all",
            "-o",
            out.to_str().unwrap(),
            "src/main.morrow",
        ],
        &[
            ("CC", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_GNU", trap_text.as_str()),
            ("MORROW_CC_AARCH64_LINUX_GNU", trap_text.as_str()),
            ("MORROW_CC_X86_64_WINDOWS_GNU", trap_text.as_str()),
            ("MORROW_CC_X86_64_MACOS", trap_text.as_str()),
            ("MORROW_CC_AARCH64_MACOS", trap_text.as_str()),
            ("PATH", trap_path.as_str()),
        ],
    );
    let text = ok(&build, "C-library VM-fused all-target build");
    for target in runtime::runtime_targets() {
        assert!(
            text.contains(&format!("built VM-fused executable for {}", target.id)),
            "{text}"
        );
        let output_path = output_name(&out, target, "VmCLib");
        assert!(output_path.is_file(), "missing {}", output_path.display());
        let bytes = std::fs::read(&output_path).unwrap();
        let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
        let module = morrow_bytecode::decode(payload).expect("decode payload");
        let (file, expected): (&str, &[u8]) = match target.id {
            "linux-aarch64" => ("libvmlib.so", linux_arm.as_slice()),
            "macos-x86_64" => ("libvmlib.dylib", mac_x86.as_slice()),
            "macos-aarch64" => ("libvmlib.dylib", mac_arm.as_slice()),
            "windows-x86_64" => ("vmlib.dll", windows.as_slice()),
            _ => {
                // The host target file is a real ELF shared library.
                let asset = module
                    .assets
                    .iter()
                    .find(|asset| asset.name == "__morrow_native/lib/libvmlib.so")
                    .expect("host library asset");
                assert!(asset.bytes.starts_with(b"\x7fELF"), "host .so is not ELF");
                assert!(module
                    .assets
                    .iter()
                    .any(|asset| asset.name == "__morrow_native/manifest.json"));
                continue;
            }
        };
        let asset_name = format!("__morrow_native/lib/{file}");
        let asset = module
            .assets
            .iter()
            .find(|asset| asset.name == asset_name)
            .unwrap_or_else(|| panic!("missing {} in {}", asset_name, target.id));
        assert_eq!(
            asset.bytes, expected,
            "wrong library bytes for {}",
            target.id
        );
    }
    assert!(text.contains("no native compiler was used"), "{text}");
    assert!(!base.join("COMPILER_INVOKED").exists());
    assert_no_side_effect(&side_effect);

    let host_built = output_name(&out, host_target(), "VmCLib");
    let moved = base.join("moved");
    std::fs::copy(&host_built, &moved).unwrap();
    let run = Command::new(&moved)
        .output()
        .expect("run host C VM-fused app");
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "42\nvmlib 1\n");

    // Missing packaged native libraries for one target produce a clear error
    // and never fall back to native compilation.
    std::fs::remove_dir_all(native.join("windows-x86_64")).unwrap();
    let missing = morrow_with_env(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            "windows-x86_64",
            "-o",
            base.join("missing-windows").to_str().unwrap(),
            "src/main.morrow",
        ],
        &[("CC", trap_text.as_str()), ("PATH", trap_path.as_str())],
    );
    assert_eq!(missing.status.code(), Some(1));
    let message = stderr(&missing);
    assert!(
        message.contains("no native libraries for target `windows-x86_64`"),
        "{message}"
    );
    assert!(message.contains("native/windows-x86_64"), "{message}");
    assert!(!base.join("missing-windows").exists());
    assert!(!base.join("COMPILER_INVOKED").exists());
    assert_no_side_effect(&side_effect);
    let _ = std::fs::remove_dir_all(base);
}

// ---------------------------------------------------------------------------
// MorrowVM C FFI structs, pointers, ABI layouts and unsupported constructs
// ---------------------------------------------------------------------------

fn find_struct<'a>(
    descriptor: &'a morrow_package::CAbiDescriptor,
    name: &str,
) -> &'a morrow_package::CAbiStruct {
    descriptor
        .structs
        .iter()
        .find(|structure| structure.name == name)
        .unwrap_or_else(|| panic!("missing C ABI struct `{name}`"))
}

fn find_function<'a>(
    descriptor: &'a morrow_package::CAbiDescriptor,
    name: &str,
) -> &'a morrow_package::CAbiFunction {
    descriptor
        .functions
        .iter()
        .find(|function| function.name == name)
        .unwrap_or_else(|| panic!("missing C ABI function `{name}`"))
}

#[test]
fn c_abi_descriptor_layouts_alignment_padding_pointers_and_target_widths() {
    use morrow_package::{c_abi_descriptor, CAbiType};

    let header = r#"
typedef struct Vec2 { float x; float y; } Vec2;
typedef struct Pad { char c; int i; } Pad;
typedef struct Mixed { int i; float f; } Mixed;
typedef struct Nested { char c; Vec2 v; int arr[3]; } Nested;
typedef struct Texture { unsigned int id; int width; int height; int mipmaps; int format; } Texture;
typedef Texture Texture2D;
typedef struct Holder { Texture2D texture; } Holder;
typedef struct Longs { long value; } Longs;
typedef struct Opaque Opaque;
typedef union Choice { int i; float f; } Choice;
typedef struct Bits { unsigned int a : 3; unsigned int b : 5; } Bits;

void take_texture(Texture2D texture);
Texture2D make_texture(unsigned int id, int width, int height);
int sum_points(const Vec2 *points, int count);
Vec2 *point_new(int x, int y);
void take_ptr(void *handle);
long host_long(long value);
Choice get_choice(void);
int bit_sum(Bits bits);
int variadic_sum(int count, ...);
int opaque_call(Opaque *handle);
void call_cb(void (*cb)(int));
"#;

    let unix = c_abi_descriptor(&[header.to_string()], "unix");
    let windows = c_abi_descriptor(&[header.to_string()], "windows");

    let vec2 = find_struct(&unix, "Vec2");
    assert_eq!((vec2.size, vec2.align), (8, 4));
    assert_eq!(
        vec2.fields
            .iter()
            .map(|field| (field.name.as_str(), field.offset, field.ty.clone()))
            .collect::<Vec<_>>(),
        vec![("x", 0, CAbiType::Float(32)), ("y", 4, CAbiType::Float(32)),]
    );

    let pad = find_struct(&unix, "Pad");
    assert_eq!((pad.size, pad.align), (8, 4));
    assert_eq!(pad.fields[0].offset, 0);
    assert_eq!(pad.fields[1].offset, 4);
    assert_eq!(pad.fields[0].ty, CAbiType::Char);
    assert_eq!(pad.fields[1].ty, CAbiType::Int(32, true));

    let mixed = find_struct(&unix, "Mixed");
    assert_eq!((mixed.size, mixed.align), (8, 4));
    assert_eq!(mixed.fields[0].offset, 0);
    assert_eq!(mixed.fields[1].offset, 4);
    assert_eq!(mixed.fields[0].ty, CAbiType::Int(32, true));
    assert_eq!(mixed.fields[1].ty, CAbiType::Float(32));

    let nested = find_struct(&unix, "Nested");
    assert_eq!((nested.size, nested.align), (24, 4));
    let nested_fields: Vec<_> = nested
        .fields
        .iter()
        .map(|field| (field.name.as_str(), field.offset))
        .collect();
    assert_eq!(nested_fields, vec![("c", 0), ("v", 4), ("arr", 12)]);
    assert_eq!(nested.fields[1].ty, CAbiType::Struct("Vec2".to_string()));
    assert_eq!(
        nested.fields[2].ty,
        CAbiType::Array(Box::new(CAbiType::Int(32, true)), 3)
    );

    let texture = find_struct(&unix, "Texture");
    assert_eq!((texture.size, texture.align), (20, 4));
    assert_eq!(
        texture
            .fields
            .iter()
            .map(|field| (field.name.as_str(), field.offset))
            .collect::<Vec<_>>(),
        vec![
            ("id", 0),
            ("width", 4),
            ("height", 8),
            ("mipmaps", 12),
            ("format", 16)
        ]
    );
    assert_eq!(texture.fields[0].ty, CAbiType::Int(32, false));

    let holder = find_struct(&unix, "Holder");
    assert_eq!((holder.size, holder.align), (20, 4));
    assert_eq!(holder.fields[0].ty, CAbiType::Struct("Texture".to_string()));

    let unix_longs = find_struct(&unix, "Longs");
    let windows_longs = find_struct(&windows, "Longs");
    assert_eq!((unix_longs.size, unix_longs.align), (8, 8));
    assert_eq!(unix_longs.fields[0].ty, CAbiType::Int(64, true));
    assert_eq!((windows_longs.size, windows_longs.align), (4, 4));
    assert_eq!(windows_longs.fields[0].ty, CAbiType::Int(32, true));

    let take_texture = find_function(&unix, "take_texture");
    assert_eq!(
        take_texture.params,
        vec![CAbiType::Struct("Texture".to_string())]
    );
    let make_texture = find_function(&unix, "make_texture");
    assert_eq!(make_texture.ret, CAbiType::Struct("Texture".to_string()));
    let sum_points = find_function(&unix, "sum_points");
    assert_eq!(
        sum_points.params[0],
        CAbiType::StructPointer("Vec2".to_string())
    );
    assert_eq!(sum_points.params[1], CAbiType::Int(32, true));
    let point_new = find_function(&unix, "point_new");
    assert_eq!(point_new.ret, CAbiType::StructPointer("Vec2".to_string()));
    let take_ptr = find_function(&unix, "take_ptr");
    assert_eq!(take_ptr.params[0], CAbiType::Pointer);
    let opaque_call = find_function(&unix, "opaque_call");
    assert_eq!(opaque_call.params[0], CAbiType::Pointer);
    assert_eq!(
        find_function(&unix, "host_long").ret,
        CAbiType::Int(64, true)
    );
    assert_eq!(
        find_function(&windows, "host_long").ret,
        CAbiType::Int(32, true)
    );
    assert_eq!(
        find_function(&unix, "host_long").params[0],
        CAbiType::Int(64, true)
    );
    assert_eq!(
        find_function(&windows, "host_long").params[0],
        CAbiType::Int(32, true)
    );

    // Bitfields and unions cannot be laid out portably; functions using them
    // must carry an explicit Unsupported marker instead of a guessed layout.
    for descriptor in [&unix, &windows] {
        assert!(descriptor
            .structs
            .iter()
            .all(|structure| structure.name != "Choice"));
        assert!(descriptor
            .structs
            .iter()
            .all(|structure| structure.name != "Bits"));
        assert_eq!(
            find_function(descriptor, "get_choice").ret,
            CAbiType::Unsupported
        );
        assert!(matches!(
            find_function(descriptor, "bit_sum").params[0],
            CAbiType::Unsupported
        ));
        assert_eq!(
            find_function(descriptor, "variadic_sum").params,
            vec![CAbiType::Int(32, true), CAbiType::Unsupported]
        );
        assert_eq!(
            find_function(descriptor, "call_cb").params,
            vec![CAbiType::Unsupported]
        );
    }
    // The legacy helper returns the same function set.
    assert_eq!(
        morrow_package::c_abi_functions(&[header.to_string()], "unix").len(),
        unix.functions.len()
    );
}

#[cfg(all(unix, target_os = "linux"))]
#[test]
fn vm_fused_c_ffi_marshals_structs_pointers_and_reports_unsupported_types() {
    if !c_compiler_available() {
        return;
    }
    let base = temp_dir("ffi-structs");
    let home = base.join("home");
    let library = base.join("ffistructs");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"ffistructs\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    let header = r#"#ifndef FFISTRUCTS_H
#define FFISTRUCTS_H
typedef struct Vec2 { float x; float y; } Vec2;
typedef struct Big { int a; double b; char tag[16]; Vec2 v; int arr[3]; } Big;
typedef struct Mixed { int i; float f; } Mixed;
typedef struct Pad { char c; int i; } Pad;
typedef struct Texture { unsigned int id; int width; int height; int mipmaps; int format; } Texture;
typedef Texture Texture2D;
typedef struct Point { int x; int y; } Point;
typedef struct PointList { int count; Point *points; } PointList;
typedef struct Opaque Opaque;
typedef union BadUnion { int i; float f; } BadUnion;
Vec2 make_v2(float x, float y);
float sum_v2(Vec2 v);
Big make_big(int a, double b, const char *tag);
Big pass_big(Big b, Vec2 extra);
int big_sum(Big a, Big b, int k);
Mixed make_mixed(int i, float f);
float sum_mixed(Mixed m);
Pad make_pad(int i);
int pad_sum(Pad p);
Texture make_texture(unsigned int id, int width, int height);
int texture_area(Texture2D texture);
Opaque *opaque_new(int value);
int opaque_get(const Opaque *handle);
void opaque_free(Opaque *handle);
int sum_points(const Point *points, int count);
PointList make_point_list(int count);
Point *point_create(int x, int y);
int point_get_x(const Point *point);
void point_free(Point *point);
BadUnion bad_union(int value);
int variadic_sum(int count, ...);
__int128 wide_add(__int128 value);
#endif
"#;
    write(&library.join("headers/ffistructs.h"), header);
    let c_source = base.join("ffistructs.c");
    write(
        &c_source,
        r#"#include "ffistructs.h"
#include <stdlib.h>
#include <string.h>
Vec2 make_v2(float x, float y) { Vec2 v = { x, y }; return v; }
float sum_v2(Vec2 v) { return v.x + v.y; }
Big make_big(int a, double b, const char *tag) {
    Big r; memset(&r, 0, sizeof r);
    r.a = a; r.b = b; strncpy(r.tag, tag, sizeof r.tag - 1);
    r.v.x = (float)a; r.v.y = (float)b; r.arr[0] = 7; r.arr[1] = 8; r.arr[2] = 9;
    return r;
}
Big pass_big(Big b, Vec2 extra) {
    b.a += (int)extra.x; b.b += extra.y; b.arr[0] += 100; b.v.x += 1.0f; return b;
}
int big_sum(Big a, Big b, int k) {
    return a.a + b.a + k + a.arr[1] + b.arr[2] + (int)(a.b + b.b);
}
Mixed make_mixed(int i, float f) { Mixed m = { i, f }; return m; }
float sum_mixed(Mixed m) { return (float)m.i + m.f; }
Pad make_pad(int i) { Pad p = { (char)(i & 0x7f), i * 2 }; return p; }
int pad_sum(Pad p) { return (int)p.c + p.i; }
Texture make_texture(unsigned int id, int w, int h) {
    Texture t = { id, w, h, 1, 7 }; return t;
}
int texture_area(Texture t) { return t.width * t.height + (int)t.id; }
struct Opaque { int value; };
Opaque *opaque_new(int value) { Opaque *o = malloc(sizeof *o); o->value = value; return o; }
int opaque_get(const Opaque *handle) { return handle ? handle->value : -1; }
void opaque_free(Opaque *handle) { free(handle); }
int sum_points(const Point *points, int count) {
    int total = 0;
    for (int i = 0; i < count; i++) total += points[i].x + points[i].y;
    return total;
}
PointList make_point_list(int count) {
    PointList list; list.count = count;
    list.points = malloc(sizeof(Point) * (count ? count : 1));
    for (int i = 0; i < count; i++) { list.points[i].x = i; list.points[i].y = i * 10; }
    return list;
}
Point *point_create(int x, int y) {
    Point *p = malloc(sizeof *p); p->x = x; p->y = y; return p;
}
int point_get_x(const Point *point) { return point ? point->x : -1; }
void point_free(Point *point) { free(point); }
BadUnion bad_union(int value) { BadUnion b; b.i = value; return b; }
int variadic_sum(int count, ...) { return count; }
__int128 wide_add(__int128 value) { return value + 1; }
"#,
    );
    let native_dir = library.join("native/linux-x86_64");
    std::fs::create_dir_all(&native_dir).unwrap();
    let compiled = Command::new("cc")
        .args(["-shared", "-fPIC", "-I"])
        .arg(library.join("headers"))
        .arg("-o")
        .arg(native_dir.join("libffistructs.so"))
        .arg(&c_source)
        .output()
        .expect("compile struct FFI library");
    assert!(
        compiled.status.success(),
        "struct FFI fixture compile failed: {}",
        stderr(&compiled)
    );

    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"FfiStructApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nffistructs = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        r#"use ffistructs

fn main() {
    let v: Vec2 = make_v2(1.5, 2.25)
    print(v.x)
    print(v.y)
    print(sum_v2(v))

    let big: Big = make_big(5, 6.5, "hello")
    print(big.a)
    print(big.b)
    print(big.tag.trim())
    print(big.v.x)
    print(big.v.y)
    print(big.arr[0])
    print(big.arr[2])
    let extra: Vec2 = make_v2(2.0, 1.5)
    let big2: Big = pass_big(big, extra)
    print(big2.a)
    print(big2.b)
    print(big2.v.x)
    print(big2.arr[0])
    let big3: Big = make_big(11, 3.0, "world")
    print(big_sum(big, big3, 100))

    let mixed: Mixed = make_mixed(9, 0.5)
    print(mixed.i)
    print(mixed.f)
    print(sum_mixed(mixed))
    let pad: Pad = make_pad(7)
    print(pad.i)
    print(pad_sum(pad))

    let tex: Texture2D = make_texture(42, 16, 9)
    print(tex.id)
    print(tex.width)
    print(tex.height)
    print(texture_area(tex))

    let handle: Int = opaque_new(123)
    print(opaque_get(handle))
    opaque_free(handle)
    print(opaque_get(0))

    let points: List<Point> = [{ x: 1, y: 2 }, { x: 10, y: 20 }, { x: 100, y: 200 }]
    print(sum_points(points, 3))
    let list: PointList = make_point_list(3)
    print(list.count)
    print(sum_points(list.points, list.count))
    let point: List<Point> = point_create(77, 88)
    print(point_get_x(point))
    point_free(point)
}
"#,
    );
    let trap = base.join("compiler-trap.sh");
    write(
        &trap,
        format!(
            "#!/bin/sh\nprintf invoked > '{}'\nexit 99\n",
            base.join("COMPILER_INVOKED").display()
        ),
    );
    make_executable(&trap);
    let trap_text = trap.display().to_string();
    let trap_path = format!("{}:/usr/bin:/bin", base.display());
    let archives = default_archives(None);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("FfiStructApp");
    let build = morrow_with_env(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
        &[
            ("CC", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_GNU", trap_text.as_str()),
            ("PATH", trap_path.as_str()),
        ],
    );
    let text = ok(&build, "struct FFI VM-fused build");
    assert!(text.contains("no native compiler was used"), "{text}");
    assert!(!base.join("COMPILER_INVOKED").exists());

    let bytes = std::fs::read(&built).unwrap();
    let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
    let module = morrow_bytecode::decode(payload).expect("decode payload");
    let manifest_asset = module
        .assets
        .iter()
        .find(|asset| asset.name == "__morrow_native/manifest.json")
        .expect("native manifest asset");
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_asset.bytes).unwrap();
    assert_eq!(manifest["version"], 2);
    assert_eq!(manifest["target"], host_target().id);
    assert!(manifest["functions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|function| function["name"] == "make_texture"));
    assert!(manifest["structs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|structure| structure["name"] == "Big"));
    let structs = manifest["structs"].as_array().unwrap();
    let big = structs
        .iter()
        .find(|structure| structure["name"] == "Big")
        .unwrap();
    assert_eq!(big["size"], 56);
    let tex = structs
        .iter()
        .find(|structure| structure["name"] == "Texture")
        .unwrap();
    assert_eq!(tex["size"], 20);
    assert_eq!(tex["align"], 4);

    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("FfiStructApp");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = Command::new(&moved).output().expect("run moved FFI app");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&run),
        stderr(&run)
    );
    let expected = "1.5\n2.25\n3.75\n5\n6.5\nhello\n5.0\n6.5\n7\n9\n7\n8.0\n6.0\n107\n142\n9\n0.5\n9.5\n14\n21\n42\n16\n9\n186\n123\n-1\n333\n3\n33\n77\n";
    assert_eq!(stdout(&run), expected);

    // Calling a function with an unsupported C ABI construct must fail with a
    // precise diagnostic naming the function, not crash or silently guess.
    let bad_project = base.join("bad-app");
    write(
        &bad_project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"BadFfiApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nffistructs = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &bad_project.join("src/main.morrow"),
        "use ffistructs\n\nfn main() {\n    wide_add(1)\n}\n",
    );
    let bad_out = base.join("BadFfiApp");
    let bad_build = morrow_with_env(
        &bad_project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "-o",
            bad_out.to_str().unwrap(),
            "src/main.morrow",
        ],
        &[
            ("CC", trap_text.as_str()),
            ("MORROW_CC_X86_64_LINUX_GNU", trap_text.as_str()),
            ("PATH", trap_path.as_str()),
        ],
    );
    ok(&bad_build, "unsupported FFI VM-fused build");
    let bad_run = Command::new(&bad_out)
        .output()
        .expect("run unsupported FFI app");
    assert!(
        !bad_run.status.success(),
        "unsupported FFI call unexpectedly succeeded"
    );
    let bad_error = format!("{}{}", stdout(&bad_run), stderr(&bad_run));
    assert!(bad_error.contains("wide_add"), "{bad_error}");
    assert!(bad_error.contains("unsupported C"), "{bad_error}");
    assert!(bad_error.contains("VM-fused C interop"), "{bad_error}");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn vm_fused_windows_target_assembly_keeps_pe_payload_target_manifest_and_dll() {
    let base = temp_dir("windows-asm");
    let home = base.join("home");
    let library = base.join("winlib");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"winlib\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("headers/winlib.h"),
        "#ifndef WINLIB_H\n#define WINLIB_H\ntypedef struct WinPair { int left; int right; } WinPair;\nWinPair win_pair(int left, int right);\nint win_value(void);\n#endif\n",
    );
    let windows_target = runtime::resolve_runtime_target("windows-x86_64").expect("windows target");
    let dll_bytes = b"MZ-WINDOWS-X86_64-WINLIB-FIXTURE".to_vec();
    write(
        &library.join("native/windows-x86_64/winlib.dll"),
        &dll_bytes,
    );
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"WinApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nwinlib = {{ path = \"{}\" }}\n",
            library.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        "use winlib\n\nfn main() {\n    let pair = win_pair(1, 2)\n    print(pair.left + pair.right)\n    print(win_value())\n}\n",
    );

    let mut archives = default_archives(None);
    let mut win_runtime = fake_runtime_with_format(windows_target);
    win_runtime.extend_from_slice(b"MORROW-VMFUSE-1\0");
    archives.insert(
        windows_target.archive.to_string(),
        archive_for_target(windows_target, &win_runtime),
    );
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("WinApp.exe");
    let build = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            "windows-x86_64",
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    let text = ok(&build, "Windows VM-fused assembly");
    assert!(
        text.contains("built VM-fused executable for windows-x86_64"),
        "{text}"
    );
    assert!(text.contains("no native compiler was used"), "{text}");
    let bytes = std::fs::read(&built).unwrap();
    assert!(
        assert_target_executable_format(&bytes, windows_target),
        "output is not a Windows x86_64 PE image"
    );
    let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
    let module = morrow_bytecode::decode(payload).expect("decode payload");
    let manifest_asset = module
        .assets
        .iter()
        .find(|asset| asset.name == "__morrow_native/manifest.json")
        .expect("native manifest asset");
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_asset.bytes).unwrap();
    assert_eq!(manifest["version"], 2);
    assert_eq!(manifest["target"], "windows-x86_64");
    assert!(manifest["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|library| library == "__morrow_native/lib/winlib.dll"));
    assert!(manifest["structs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|structure| structure["name"] == "WinPair"
            && structure["size"] == 8
            && structure["align"] == 4));
    let dll = module
        .assets
        .iter()
        .find(|asset| asset.name == "__morrow_native/lib/winlib.dll")
        .expect("embedded Windows DLL");
    assert_eq!(dll.bytes, dll_bytes);

    // On a real Windows host this runtime is the current host runtime and the
    // same application executes; on other hosts only assembly is verified.
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(windows)]
#[test]
fn vm_fused_windows_runtime_starts_and_runs_a_pure_morrow_app() {
    let base = temp_dir("windows-runtime");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"WinRuntime\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(
        &project.join("src/main.morrow"),
        "fn main() {\n    print(\"windows runtime started\")\n}\n",
    );
    let archives = default_archives(None);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("WinRuntime.exe");
    let build = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    let text = ok(&build, "Windows host VM-fused build");
    assert!(text.contains("no native compiler was used"), "{text}");
    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("WinRuntime.exe");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let child_tmp = base.join("child-tmp");
    std::fs::create_dir_all(&child_tmp).unwrap();
    let run = Command::new(&moved)
        .env("TMPDIR", &child_tmp)
        .output()
        .expect("run Windows VM-fused app");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&run),
        stderr(&run)
    );
    assert_eq!(stdout(&run), "windows runtime started\n");
    let leftovers: Vec<_> = std::fs::read_dir(&child_tmp).unwrap().flatten().collect();
    assert!(
        leftovers.is_empty(),
        "temporary extraction dir was not cleaned: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn vm_fused_assignment_forms_match_the_interpreter() {
    let base = temp_dir("assignments");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"AssignApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"slight\"\n",
    );
    write(
        &project.join("src/GameState.morrow"),
        "enum GameState { Playing, Start, Gameover }\n",
    );
    let source = r#"type Point = { x: Int, y: Int }
type Counter = { value: Int, items: List<Int>, child: Point }
type Config = { gravity: Number = 900 }
var CONFIG: Config
var state: GameState = .Start
var total: Int = 1
var tally: Int = 5
var numbers: List<Int> = [1, 2]
var calls: Int = 0

fn input() { print("user input") }
fn takesInt(n: Int) -> Int { return n }
fn bump(p: mut Int) {
    p += 1
}
fn next() -> Int {
    calls += 1
    return calls
}

fn main() {
    input()
    print("defaults {CONFIG.gravity} {state == GameState.Start}")
    CONFIG.gravity -= 100
    var local: Config
    local.gravity += 1
    print("local {local.gravity}")
    var ratio: Number = 1
    ratio += 2.75
    print("narrowed {takesInt(ratio)}")
    total = 7
    print("global {total}")
    tally += 3
    print("compound global {tally}")
    numbers[1] += 5
    print("list {numbers}")
    bump(numbers[0])
    print("mut list {numbers}")
    var c = Counter { value: 1, items: [2, 3], child: Point { x: 4, y: 5 } }
    c.child.x = 9
    c.child.y += 2
    c.items[0] = 8
    c.items[1] += 4
    bump(c.child.x)
    print("nested {c.child.x} {c.child.y} items {c.items}")
    var m: Map<Text, Int> = map { "a": 1 }
    m["a"] += 2
    m["b"] = 4
    print("map {m[\"a\"] ?? 0} {m[\"b\"] ?? 0}")
    var mi: Map<Int, Text> = Map.new()
    mi[1] = "one"
    mi[2] = mi[1] ?? "?"
    print("imap {mi[1] ?? \"?\"} {mi[2] ?? \"?\"}")
    var xs = [1, 2]
    xs[0] = next()
    print("xs {xs} calls {calls}")
    var ys = [1, 2]
    ys[0] += next()
    print("ys {ys} calls {calls}")
}
"#;
    write(&project.join("src/main.morrow"), source);
    let expected = concat!(
        "user input\ndefaults 900 true\nlocal 901\nnarrowed 3\n",
        "global 7\ncompound global 8\nlist [1, 7]\nmut list [2, 7]\n",
        "nested 10 7 items [8, 7]\nmap 3 4\nimap one one\n",
        "xs [1, 2] calls 1\nys [3, 2] calls 2\n"
    );
    let interpreted = morrow(&project, &home, None, &["run", "src/main.morrow"]);
    assert_eq!(ok(&interpreted, "interpreter assignment run"), expected);

    let archives = default_archives(None);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("AssignApp");
    let build = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    ok(&build, "assignment VM-fused build");

    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("AssignApp");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = Command::new(&moved)
        .output()
        .expect("run moved assignment app");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&run),
        stderr(&run)
    );
    assert_eq!(stdout(&run), expected);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn vm_fused_assets_directory_preserves_relative_paths_after_moving_executable() {
    let base = temp_dir("assets-relative");
    let home = base.join("home");
    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"AssetApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(&project.join("assets/note.txt"), "relative asset works\n");
    write(
        &project.join("src/main.morrow"),
        "fn main(assets: Assets) throws IOError {\n    let text = assets.readText(\"assets/note.txt\")?\n    print(text.trim())\n}\n",
    );
    let archives = default_archives(None);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("AssetApp");
    let build = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "--assets",
            "assets/",
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    let text = ok(&build, "relative assets VM-fused build");
    assert!(text.contains("no native compiler was used"), "{text}");
    let bytes = std::fs::read(&built).unwrap();
    let payload = morrow_bytecode::embedded_payload(&bytes).expect("embedded MPK payload");
    let module = morrow_bytecode::decode(payload).expect("decode payload");
    assert!(
        module
            .assets
            .iter()
            .any(|asset| asset.name == "assets/note.txt"),
        "asset names: {:?}",
        module
            .assets
            .iter()
            .map(|asset| &asset.name)
            .collect::<Vec<_>>()
    );

    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("AssetApp");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let child_tmp = base.join("child-tmp");
    std::fs::create_dir_all(&child_tmp).unwrap();
    let run = Command::new(&moved)
        .env("TMPDIR", &child_tmp)
        .output()
        .expect("run moved asset app");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&run),
        stderr(&run)
    );
    assert_eq!(stdout(&run), "relative asset works\n");
    let leftovers: Vec<_> = std::fs::read_dir(&child_tmp).unwrap().flatten().collect();
    assert!(
        leftovers.is_empty(),
        "temporary extraction dir was not cleaned: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn native_library_package_compiles_morrow_helpers_for_every_execution_model() {
    let base = temp_dir("native-morrow-package");
    let home = base.join("home");
    let library = base.join("nativehelper");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"nativehelper\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("src/lib.morrow"),
        r#"pub type Rectangle = {
    x: Float,
    y: Float,
    width: Float,
    height: Float
}

pub fn rectangle(x: Float, y: Float, width: Float, height: Float) -> Rectangle {
    let result: Rectangle = {
        x: x,
        y: y,
        width: width,
        height: height
    }
    return result
}

pub fn twice(value: Int) -> Int {
    return value * 2
}
"#,
    );
    // A package-native resource remains in the archive beside the helpers.
    write(
        &library.join("native/linux-x86_64/notes.txt"),
        "native resource\n",
    );
    let archive = base.join("nativehelper-1.0.0.mpk");
    let packaged = morrow(
        &library,
        &home,
        None,
        &["package", ".", "-o", archive.to_str().unwrap()],
    );
    ok(&packaged, "package native-library with Morrow helpers");

    let inspected = morrow(
        &library,
        &home,
        None,
        &["inspect", archive.to_str().unwrap(), "--list", "--verify"],
    );
    let listing = ok(&inspected, "inspect native helper package");
    assert!(listing.contains("kind: native-library"), "{listing}");
    assert!(listing.contains("bytecode/lib.mbc"), "{listing}");
    assert!(listing.contains("headers/nativehelper.mh"), "{listing}");
    assert!(
        listing.contains("native/linux-x86_64/notes.txt"),
        "{listing}"
    );
    let reader = PackageReader::open(&archive).unwrap();
    let metadata = String::from_utf8(reader.read("metadata/package.toml").unwrap()).unwrap();
    assert!(
        metadata.contains("bytecode = \"bytecode/lib.mbc\""),
        "{metadata}"
    );
    let module = reader
        .read_bytecode("bytecode/lib.mbc")
        .expect("package bytecode decodes");
    assert!(
        module
            .program
            .items
            .iter()
            .any(|item| item.name() == Some("rectangle")),
        "compiled helper module is missing rectangle"
    );

    let project = base.join("app");
    write(
        &project.join("morrow.toml"),
        &format!(
            "[package]\nname = \"NativeHelperApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nnativehelper = {{ path = \"{}\" }}\n",
            archive.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &project.join("src/main.morrow"),
        r#"use nativehelper

fn main() {
    let r = rectangle(1.0, 2.0, 3.0, 4.0)
    print(r.x == 1.0 && r.y == 2.0 && r.width == 3.0 && r.height == 4.0)
    print(twice(21))
}
"#,
    );
    let expected = "true\n42\n";
    assert_eq!(
        ok(
            &morrow(&project, &home, None, &["run", "src/main.morrow"]),
            "interpreter package helper run"
        ),
        expected
    );
    assert_eq!(
        ok(
            &morrow(
                &project,
                &home,
                None,
                &["run", "--bytecode", "src/main.morrow"],
            ),
            "temporary bytecode package helper run"
        ),
        expected
    );
    let image = base.join("NativeHelperApp.mbc");
    ok(
        &morrow(
            &project,
            &home,
            None,
            &[
                "build",
                "--bytecode",
                "src/main.morrow",
                "-o",
                image.to_str().unwrap(),
            ],
        ),
        "standalone bytecode package helper build",
    );
    assert_eq!(
        ok(
            &morrow(&project, &home, None, &["vm", image.to_str().unwrap()]),
            "standalone bytecode package helper run"
        ),
        expected
    );

    let archives = default_archives(None);
    let server = MockReleaseServer::start(&release_tag(), archives, MockOptions::default());
    let built = base.join("NativeHelperApp");
    let build = morrow(
        &project,
        &home,
        Some(&server),
        &[
            "build",
            "--fused-vm",
            "--target",
            host_target().id,
            "-o",
            built.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    let build_text = ok(&build, "VM-fused native helper package build");
    assert!(
        build_text.contains("no native compiler was used"),
        "{build_text}"
    );
    let moved_dir = base.join("moved");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved = moved_dir.join("NativeHelperApp");
    std::fs::copy(&built, &moved).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = Command::new(&moved)
        .output()
        .expect("run moved VM-fused native helper app");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&run),
        stderr(&run)
    );
    assert_eq!(stdout(&run), expected);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn native_only_packages_keep_fallbacks_and_broken_bytecode_is_reported() {
    let base = temp_dir("native-bytecode-errors");
    let home = base.join("home");

    // A legitimate native-only package has no Morrow source and no bytecode.
    let nativeonly = base.join("nativeonly");
    write(
        &nativeonly.join("morrow.toml"),
        "[package]\nname = \"nativeonly\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &nativeonly.join("headers/nativeonly.h"),
        "#ifndef NATIVEONLY_H\n#define NATIVEONLY_H\nint native_value(void);\n#endif\n",
    );
    let nativeonly_archive = base.join("nativeonly-1.0.0.mpk");
    ok(
        &morrow(
            &nativeonly,
            &home,
            None,
            &["package", ".", "-o", nativeonly_archive.to_str().unwrap()],
        ),
        "package native-only library",
    );
    let listing = ok(
        &morrow(
            &nativeonly,
            &home,
            None,
            &[
                "inspect",
                nativeonly_archive.to_str().unwrap(),
                "--list",
                "--verify",
            ],
        ),
        "inspect native-only library",
    );
    assert!(!listing.contains("bytecode/lib.mbc"), "{listing}");
    let nativeonly_app = base.join("nativeonly-app");
    write(
        &nativeonly_app.join("morrow.toml"),
        &format!(
            "[package]\nname = \"NativeOnlyApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nnativeonly = {{ path = \"{}\" }}\n",
            nativeonly_archive.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &nativeonly_app.join("src/main.morrow"),
        "use nativeonly\n\nfn main() {\n    print(native_value())\n}\n",
    );
    ok(
        &morrow(&nativeonly_app, &home, None, &["check", "src/main.morrow"]),
        "native-only external declaration check",
    );

    // A native-library with Morrow source declares its module in metadata.
    let library = base.join("brokenhelper");
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"brokenhelper\"\nversion = \"1.0.0\"\nkind = \"native-library\"\n",
    );
    write(
        &library.join("src/lib.morrow"),
        "pub fn helper() -> Int {\n    return 7\n}\n",
    );
    let valid = base.join("brokenhelper.mpk");
    ok(
        &morrow(
            &library,
            &home,
            None,
            &["package", ".", "-o", valid.to_str().unwrap()],
        ),
        "package helper library",
    );
    let original = PackageReader::open(&valid).unwrap();
    let manifest =
        PackageManifest::parse(&String::from_utf8(original.read("manifest").unwrap()).unwrap())
            .unwrap();

    let rewrite = |output: &Path, bytecode: Option<&[u8]>| {
        let mut builder = PackageBuilder::new(manifest.clone());
        for path in original.entry_paths() {
            if path == "manifest" || path == "bytecode/lib.mbc" {
                continue;
            }
            builder.add_bytes(path.clone(), original.read(&path).unwrap());
        }
        if let Some(bytes) = bytecode {
            builder.add_bytes("bytecode/lib.mbc", bytes.to_vec());
        }
        builder.write(output).unwrap();
    };
    let missing = base.join("brokenhelper-missing.mpk");
    rewrite(&missing, None);
    let invalid = base.join("brokenhelper-invalid.mpk");
    rewrite(&invalid, Some(b"not a Morrow bytecode image"));

    for (archive, expected) in [
        (
            &missing,
            ["brokenhelper", "bytecode/lib.mbc", "missing"].as_slice(),
        ),
        (
            &invalid,
            ["brokenhelper", "bytecode/lib.mbc", "invalid bytecode"].as_slice(),
        ),
    ] {
        let app = base.join(format!(
            "broken-app-{}",
            archive.file_stem().unwrap().to_string_lossy()
        ));
        write(
            &app.join("morrow.toml"),
            &format!(
                "[package]\nname = \"BrokenApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nbrokenhelper = {{ path = \"{}\" }}\n",
                archive.display().to_string().replace('\\', "/")
            ),
        );
        write(
            &app.join("src/main.morrow"),
            "use brokenhelper\n\nfn main() {\n    print(helper())\n}\n",
        );
        let result = morrow(&app, &home, None, &["check", "src/main.morrow"]);
        assert_eq!(result.status.code(), Some(1), "{}", stdout(&result));
        let message = stderr(&result);
        for needle in expected {
            assert!(message.contains(needle), "{message}");
        }
    }

    // A Morrow library package also requires bytecode even without metadata.
    let broken_manifest = PackageManifest::parse(
        "[package]\nname = \"brokenlib\"\nversion = \"1.0.0\"\nkind = \"library\"\n",
    )
    .unwrap();
    let broken_package = base.join("brokenlib.mpk");
    PackageBuilder::new(broken_manifest)
        .write(&broken_package)
        .unwrap();
    let broken_app = base.join("broken-lib-app");
    write(
        &broken_app.join("morrow.toml"),
        &format!(
            "[package]\nname = \"BrokenLibApp\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nbrokenlib = {{ path = \"{}\" }}\n",
            broken_package.display().to_string().replace('\\', "/")
        ),
    );
    write(
        &broken_app.join("src/main.morrow"),
        "use brokenlib\n\nfn main() {}\n",
    );
    let result = morrow(&broken_app, &home, None, &["check", "src/main.morrow"]);
    assert_eq!(result.status.code(), Some(1), "{}", stdout(&result));
    let message = stderr(&result);
    assert!(message.contains("brokenlib"), "{message}");
    assert!(message.contains("bytecode/lib.mbc"), "{message}");
    let _ = std::fs::remove_dir_all(base);
}
