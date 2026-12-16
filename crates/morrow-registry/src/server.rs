//! A small blocking HTTP/1.1 server for the Morrow registry and website.
//!
//! It has no framework dependency: one thread per connection, `Content-Length`
//! bodies only, JSON responses and optional static-file hosting for the unified
//! website. TLS is expected to terminate in front of it (a reverse proxy or a
//! hosting platform); the CLI client supports both `http://` and `https://`.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::{AuthResponse, Registry, RegistryError, SearchQuery, API_VERSION};

const MAX_HEADER: usize = 64 * 1024;
const DEFAULT_MAX_BODY: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub bind: String,
    pub root: PathBuf,
    pub website: Option<PathBuf>,
    pub max_body: usize,
}

impl ServerConfig {
    pub fn new(root: PathBuf, bind: &str) -> ServerConfig {
        ServerConfig {
            bind: bind.to_string(),
            root,
            website: None,
            max_body: DEFAULT_MAX_BODY,
        }
    }
}

pub struct RunningServer {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RunningServer {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Run until the process is stopped (Ctrl+C or a service manager signal).
pub fn run(config: ServerConfig) -> Result<(), RegistryError> {
    let registry = Registry::open(&config.root)?;
    let listener = TcpListener::bind(&config.bind)
        .map_err(|error| RegistryError::Io(format!("cannot bind `{}`: {error}", config.bind)))?;
    let addr = listener
        .local_addr()
        .map_err(|error| RegistryError::Io(error.to_string()))?;
    let website = normalize_website(config.website.as_deref())?;
    let port = addr.port();
    let host = if addr.ip().is_unspecified() {
        "127.0.0.1".to_string()
    } else {
        addr.ip().to_string()
    };
    println!("morrow registry: listening on http://{host}:{port}");
    println!("root: {}", config.root.display());
    if let Some(website) = &website {
        println!("website: http://{host}:{port}/ ({})", website.display());
    }
    accept_loop(listener, registry, website, config.max_body, None)
}

/// Start a server on a background thread. Tests use `127.0.0.1:0`.
pub fn start(
    registry: Registry,
    website: Option<PathBuf>,
    bind: &str,
    max_body: usize,
) -> Result<RunningServer, RegistryError> {
    let listener = TcpListener::bind(bind)
        .map_err(|error| RegistryError::Io(format!("cannot bind `{bind}`: {error}")))?;
    let addr = listener
        .local_addr()
        .map_err(|error| RegistryError::Io(error.to_string()))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| RegistryError::Io(error.to_string()))?;
    let website = normalize_website(website.as_deref())?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let thread = std::thread::spawn(move || {
        let _ = accept_loop(listener, registry, website, max_body, Some(thread_stop));
    });
    Ok(RunningServer {
        addr,
        stop,
        thread: Some(thread),
    })
}

fn normalize_website(website: Option<&Path>) -> Result<Option<PathBuf>, RegistryError> {
    match website {
        Some(path) => {
            let canonical = path.canonicalize().map_err(|error| {
                RegistryError::Io(format!(
                    "cannot resolve website directory `{}`: {error}",
                    path.display()
                ))
            })?;
            if !canonical.join("index.html").is_file() {
                return Err(RegistryError::Invalid(format!(
                    "website directory `{}` has no index.html",
                    canonical.display()
                )));
            }
            Ok(Some(canonical))
        }
        None => Ok(None),
    }
}

fn accept_loop(
    listener: TcpListener,
    registry: Registry,
    website: Option<PathBuf>,
    max_body: usize,
    stop: Option<Arc<AtomicBool>>,
) -> Result<(), RegistryError> {
    loop {
        if let Some(stop) = &stop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
        }
        match listener.accept() {
            Ok((stream, _peer)) => {
                let registry = registry.clone();
                let website = website.clone();
                std::thread::spawn(move || {
                    let _ = handle_connection(stream, &registry, website.as_deref(), max_body);
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(RegistryError::Io(format!("accept failed: {error}"))),
        }
    }
}

#[derive(Debug)]
struct Request {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    fn token(&self) -> Option<&str> {
        let value = self.header("authorization")?;
        let (scheme, token) = value.split_once(' ')?;
        if scheme.eq_ignore_ascii_case("bearer") {
            Some(token.trim())
        } else {
            None
        }
    }

    fn json<T: for<'de> Deserialize<'de>>(&self) -> Result<T, RegistryError> {
        serde_json::from_slice(&self.body)
            .map_err(|error| RegistryError::Invalid(format!("invalid JSON body: {error}")))
    }
}

struct Response {
    status: u16,
    content_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: serde_json::Value) -> Response {
        Response {
            status,
            content_type: "application/json; charset=utf-8".into(),
            headers: Vec::new(),
            body: serde_json::to_vec_pretty(&value).unwrap_or_else(|_| b"{}".to_vec()),
        }
    }

    fn error(error: &RegistryError) -> Response {
        Response::json(
            error.status(),
            json!({ "error": { "code": error.code(), "message": error.to_string() } }),
        )
    }

    fn bytes(content_type: &str, body: Vec<u8>) -> Response {
        Response {
            status: 200,
            content_type: content_type.into(),
            headers: Vec::new(),
            body,
        }
    }

    fn reason(status: u16) -> &'static str {
        match status {
            200 => "OK",
            201 => "Created",
            204 => "No Content",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            411 => "Length Required",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            _ => "OK",
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    registry: &Registry,
    website: Option<&Path>,
    max_body: usize,
) -> Result<(), RegistryError> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let request = match read_request(&mut stream, max_body) {
        Ok(Some(request)) => request,
        Ok(None) => return Ok(()),
        Err((status, message)) => {
            let response = Response::json(
                status,
                json!({ "error": { "code": "invalid_request", "message": message } }),
            );
            let _ = write_response(&mut stream, &response, false);
            return Ok(());
        }
    };
    let response = if request.method == "OPTIONS" {
        Response {
            status: 204,
            content_type: String::new(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    } else if request.path == "/api" || request.path.starts_with("/api/") {
        let result = dispatch(registry, &request);
        match result {
            Ok(response) => response,
            Err(error) => Response::error(&error),
        }
    } else if let Some(website) = website {
        serve_static(website, &request)
    } else {
        Response::json(
            404,
            json!({ "error": { "code": "not_found", "message": "not found; this server has no website configured (use --website DIR)" } }),
        )
    };
    write_response(&mut stream, &response, &request.method == "HEAD")
        .map_err(|error| RegistryError::Io(error.to_string()))
}

fn read_request(stream: &mut TcpStream, max_body: usize) -> Result<Option<Request>, (u16, String)> {
    let mut buffer = Vec::with_capacity(8192);
    let mut header_end = None;
    let mut chunk = [0u8; 8192];
    while header_end.is_none() {
        let read = stream
            .read(&mut chunk)
            .map_err(|error| (400, format!("cannot read request: {error}")))?;
        if read == 0 {
            if buffer.is_empty() {
                return Ok(None);
            }
            return Err((400, "connection closed before headers ended".into()));
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > MAX_HEADER + 4 {
            return Err((413, "request headers are too large".into()));
        }
        header_end = find_header_end(&buffer);
    }
    let end = header_end.expect("header end found");
    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| (400, "empty request line".to_string()))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| (400, "missing method".to_string()))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or_else(|| (400, "missing request target".to_string()))?;
    if !matches!(
        method.as_str(),
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
    ) {
        return Err((405, format!("method `{method}` is not supported")));
    }
    let (raw_path, raw_query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err((400, "malformed request header".into()));
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    let content_length = match headers.get("content-length") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| (400, "invalid Content-Length".to_string()))?,
        None => 0,
    };
    if content_length > max_body {
        return Err((
            413,
            format!(
                "request body is {} bytes, above the {max_body}-byte limit",
                content_length
            ),
        ));
    }
    let body_start = end + 4;
    if buffer.len() > body_start + content_length {
        buffer.truncate(body_start + content_length);
    }
    while buffer.len() < body_start + content_length {
        let remaining = body_start + content_length - buffer.len();
        let want = remaining.min(chunk.len());
        let read = stream
            .read(&mut chunk[..want])
            .map_err(|error| (400, format!("cannot read request body: {error}")))?;
        if read == 0 {
            return Err((400, "request body ended early".into()));
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body = buffer[body_start..body_start + content_length].to_vec();
    let query = parse_query(raw_query);
    Ok(Some(Request {
        method,
        path: raw_path.to_string(),
        query,
        headers,
        body,
    }))
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn write_response(
    stream: &mut TcpStream,
    response: &Response,
    head_only: bool,
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        Response::reason(response.status),
        if head_only {
            response.body.len()
        } else {
            response.body.len()
        }
    );
    if !response.content_type.is_empty() {
        head.push_str(&format!("Content-Type: {}\r\n", response.content_type));
    }
    head.push_str("Access-Control-Allow-Origin: *\r\n");
    head.push_str("Access-Control-Allow-Headers: Authorization, Content-Type, X-Morrow-Signature, X-Morrow-Public-Key\r\n");
    head.push_str("Access-Control-Allow-Methods: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS\r\n");
    head.push_str("Access-Control-Expose-Headers: X-Checksum-Sha256, X-Morrow-Public-Key, X-Morrow-Signature, Content-Disposition\r\n");
    head.push_str("X-Content-Type-Options: nosniff\r\n");
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(&response.body)?;
    }
    stream.flush()
}

fn dispatch(registry: &Registry, request: &Request) -> Result<Response, RegistryError> {
    // Split the raw path first, then decode each segment, so a qualified
    // package name sent as `%40publisher%2Fname` stays one route segment.
    let decoded: Vec<String> = request
        .path
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(percent_decode)
        .collect();
    let segments: Vec<&str> = decoded.iter().map(String::as_str).collect();
    // Every API route starts with /api/v1.
    if segments.len() < 3 || segments[0] != "api" || segments[1] != "v1" {
        return Err(RegistryError::NotFound(format!(
            "no API route for `{}`",
            request.path
        )));
    }
    let route = &segments[2..];
    let method = request.method.as_str();
    match (method, route) {
        ("GET", ["health"]) => Ok(Response::json(
            200,
            json!({
                "status": "ok",
                "api": API_VERSION,
                "package_format": format!("{}.{}", morrow_package::FORMAT_MAJOR, morrow_package::FORMAT_MINOR),
            }),
        )),
        ("POST", ["accounts"]) => {
            #[derive(Deserialize)]
            struct Body {
                username: String,
                password: String,
                #[serde(default)]
                email: Option<String>,
            }
            let body: Body = request.json()?;
            let response =
                registry.register(&body.username, &body.password, body.email.as_deref())?;
            Ok(Response::json(
                201,
                serde_json::to_value(response).expect("auth"),
            ))
        }
        ("POST", ["login"]) => {
            #[derive(Deserialize)]
            struct Body {
                username: String,
                password: String,
            }
            let body: Body = request.json()?;
            let response = registry.login(&body.username, &body.password)?;
            Ok(Response::json(
                200,
                serde_json::to_value(response).expect("auth"),
            ))
        }
        ("POST", ["tokens"]) => {
            #[derive(Deserialize)]
            struct Body {
                username: String,
                password: String,
                #[serde(default)]
                label: String,
            }
            let body: Body = request.json()?;
            let response: AuthResponse =
                registry.create_token(&body.username, &body.password, &body.label)?;
            Ok(Response::json(
                201,
                serde_json::to_value(response).expect("auth"),
            ))
        }
        ("DELETE", ["tokens", id]) => {
            let token = require_bearer(request)?;
            registry.revoke_token(token, id)?;
            Ok(Response::json(200, json!({ "revoked": id })))
        }
        ("GET", ["me"]) => {
            let token = require_bearer(request)?;
            let user = registry
                .authenticate(token)
                .ok_or_else(|| RegistryError::Unauthorized("invalid API token".into()))?;
            let packages = registry.account_packages(token)?;
            let reports = registry.reports_for_owner(token)?;
            let tokens = registry.token_summaries(token)?;
            Ok(Response::json(
                200,
                json!({ "user": user, "packages": packages, "reports": reports, "tokens": tokens }),
            ))
        }
        ("PATCH", ["me"]) => {
            #[derive(Deserialize)]
            struct Body {
                #[serde(default)]
                display_name: Option<String>,
                #[serde(default)]
                bio: Option<String>,
            }
            let token = require_bearer(request)?;
            let body: Body = request.json()?;
            let user = registry.update_profile(
                token,
                body.display_name.as_deref(),
                body.bio.as_deref(),
            )?;
            Ok(Response::json(
                200,
                serde_json::to_value(user).expect("user"),
            ))
        }
        ("GET", ["users", username]) => {
            let profile = registry.user_profile(request.token(), username)?;
            Ok(Response::json(200, profile))
        }
        ("POST", ["orgs"]) => {
            #[derive(Deserialize)]
            struct Body {
                name: String,
                #[serde(default)]
                display_name: Option<String>,
            }
            let token = require_bearer(request)?;
            let body: Body = request.json()?;
            let org =
                registry.create_organization(token, &body.name, body.display_name.as_deref())?;
            Ok(Response::json(201, serde_json::to_value(org).expect("org")))
        }
        ("GET", ["orgs", name]) => {
            let info = registry.organization_info(name)?;
            Ok(Response::json(200, info))
        }
        ("POST", ["orgs", name, "members"]) => {
            #[derive(Deserialize)]
            struct Body {
                action: String,
                user: String,
            }
            let token = require_bearer(request)?;
            let body: Body = request.json()?;
            let org = registry.edit_organization_members(token, name, &body.action, &body.user)?;
            Ok(Response::json(200, serde_json::to_value(org).expect("org")))
        }
        ("GET", ["packages"]) => {
            let query = SearchQuery {
                q: request.query.get("q").cloned().unwrap_or_default(),
                kind: request.query.get("kind").cloned(),
                category: request.query.get("category").cloned(),
                keyword: request.query.get("keyword").cloned(),
                owner: request.query.get("owner").cloned(),
                limit: request
                    .query
                    .get("limit")
                    .and_then(|value| value.parse().ok()),
            };
            let response = registry.search(request.token(), &query)?;
            Ok(Response::json(
                200,
                serde_json::to_value(response).expect("search"),
            ))
        }
        ("POST", ["packages"]) => {
            let token = require_bearer(request)?;
            let public_key = request.header("x-morrow-public-key").unwrap_or("");
            let signature = request.header("x-morrow-signature").unwrap_or("");
            let signature_headers = if public_key.is_empty() && signature.is_empty() {
                None
            } else {
                Some((public_key, signature))
            };
            let record = registry.publish(Some(token), &request.body, signature_headers)?;
            let package_name = morrow_package::PackageReader::from_bytes(request.body.clone())
                .map(|reader| reader.package_info().name.clone())
                .unwrap_or_default();
            Ok(Response::json(
                201,
                json!({
                    "name": package_name,
                    "version": record.version,
                    "sha256": record.sha256,
                    "size": record.size,
                    "published": true,
                    "signed": record.signature.is_some(),
                }),
            ))
        }
        ("GET", ["packages", name]) => {
            let detail = registry.package_detail(request.token(), name)?;
            Ok(Response::json(
                200,
                serde_json::to_value(detail).expect("detail"),
            ))
        }
        ("GET", ["packages", name, "download"]) => download_response(registry, request, name, None),
        ("GET", ["packages", name, version]) if *version != "download" => {
            let detail = registry.version_detail(request.token(), name, version)?;
            Ok(Response::json(200, detail))
        }
        ("GET", ["packages", name, version, "download"]) => {
            download_response(registry, request, name, Some(version))
        }
        ("POST", ["packages", name, version, "yank"]) => {
            #[derive(Deserialize)]
            struct Body {
                reason: String,
            }
            let token = require_bearer(request)?;
            let body: Body = request.json()?;
            let record = registry.yank(token, name, version, &body.reason)?;
            Ok(Response::json(
                200,
                serde_json::to_value(record).expect("version"),
            ))
        }
        ("POST", ["packages", name, "owners"]) => {
            #[derive(Deserialize)]
            struct Body {
                action: String,
                user: String,
            }
            let token = require_bearer(request)?;
            let body: Body = request.json()?;
            let record = registry.edit_owners(token, name, &body.action, &body.user)?;
            Ok(Response::json(
                200,
                json!({ "name": record.name, "owners": record.owners }),
            ))
        }
        ("POST", ["reports"]) => {
            #[derive(Deserialize)]
            struct Body {
                package: String,
                #[serde(default)]
                version: Option<String>,
                message: String,
            }
            let body: Body = request.json()?;
            let report = registry.submit_report(
                request.token(),
                &body.package,
                body.version.as_deref(),
                &body.message,
            )?;
            Ok(Response::json(
                201,
                serde_json::to_value(report).expect("report"),
            ))
        }
        ("GET", ["reports"]) => {
            let token = require_bearer(request)?;
            let reports = registry.reports_for_owner(token)?;
            Ok(Response::json(200, json!({ "reports": reports })))
        }
        ("POST", ["reports", id, "resolve"]) => {
            let token = require_bearer(request)?;
            let report = registry.resolve_report(token, id)?;
            Ok(Response::json(
                200,
                serde_json::to_value(report).expect("report"),
            ))
        }
        _ => Err(RegistryError::NotFound(format!(
            "no API route for {} {}",
            method, request.path
        ))),
    }
}

fn download_response(
    registry: &Registry,
    request: &Request,
    name: &str,
    version: Option<&str>,
) -> Result<Response, RegistryError> {
    let (bytes, record) = registry.download(request.token(), name, version)?;
    let mut response = Response::bytes("application/octet-stream", bytes);
    response.headers.push((
        "Content-Disposition".into(),
        format!("attachment; filename=\"{name}-{}.mpk\"", record.version),
    ));
    response
        .headers
        .push(("X-Checksum-Sha256".into(), record.sha256.clone()));
    if let Some(signature) = &record.signature {
        response
            .headers
            .push(("X-Morrow-Public-Key".into(), signature.public_key.clone()));
        response
            .headers
            .push(("X-Morrow-Signature".into(), signature.signature.clone()));
    }
    Ok(response)
}

fn require_bearer(request: &Request) -> Result<&str, RegistryError> {
    request
        .token()
        .ok_or_else(|| RegistryError::Unauthorized("a Bearer API token is required".into()))
}

fn serve_static(root: &Path, request: &Request) -> Response {
    if request.method != "GET" && request.method != "HEAD" {
        return Response::json(
            405,
            json!({ "error": { "code": "method_not_allowed", "message": "static files are read-only" } }),
        );
    }
    let decoded_path = percent_decode(request.path.trim_start_matches('/'));
    let decoded = decoded_path.as_str();
    let candidate = if decoded.is_empty() {
        "index.html".to_string()
    } else {
        decoded.to_string()
    };
    let mut safe = true;
    for segment in candidate.split('/') {
        if segment == ".." || segment.contains('\\') || segment.contains('\0') {
            safe = false;
            break;
        }
    }
    if !safe {
        return Response::json(
            400,
            json!({ "error": { "code": "invalid_path", "message": "invalid path" } }),
        );
    }
    let mut path = root.join(&candidate);
    if path.is_dir() {
        path = path.join("index.html");
    }
    if !path.is_file() {
        // Single-page app fallback for routes without a file extension.
        if !candidate.contains('.') {
            let fallback = root.join("index.html");
            return static_file(&fallback);
        }
        return Response::json(
            404,
            json!({ "error": { "code": "not_found", "message": "file not found" } }),
        );
    }
    match path.canonicalize() {
        Ok(canonical) if canonical.starts_with(root) => static_file(&canonical),
        _ => Response::json(
            403,
            json!({ "error": { "code": "forbidden", "message": "path is outside the website directory" } }),
        ),
    }
}

fn static_file(path: &Path) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => {
            let content_type = match path.extension().and_then(|value| value.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
                Some("json") => "application/json; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                Some("jpg") | Some("jpeg") => "image/jpeg",
                Some("ico") => "image/x-icon",
                Some("wasm") => "application/wasm",
                Some("txt") | Some("md") => "text/plain; charset=utf-8",
                _ => "application/octet-stream",
            };
            Response::bytes(content_type, bytes)
        }
        Err(_) => Response::json(
            404,
            json!({ "error": { "code": "not_found", "message": "file not found" } }),
        ),
    }
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        values.insert(query_decode(key), query_decode(value));
    }
    values
}

fn query_decode(text: &str) -> String {
    percent_decode(&text.replace('+', " "))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                output.push(((high << 4) | low) as u8);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_package::{PackageBuilder, PackageManifest};
    use std::io::{Read, Write};

    fn temp_dir(label: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "morrow-registry-server-{}-{label}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        directory
    }

    fn archive() -> Vec<u8> {
        let manifest = PackageManifest::parse(
            "[package]\nname = \"webdemo\"\nversion = \"0.1.0\"\nkind = \"application\"\ndescription = \"Demo\"\n",
        )
        .unwrap();
        let mut builder = PackageBuilder::new(manifest);
        builder.add_bytes("bytecode/main.mbc", b"MORROWBC".to_vec());
        let directory = temp_dir("archive");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("webdemo.mpk");
        builder.write(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_dir_all(directory);
        bytes
    }

    fn http(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, BTreeMap<String, String>, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).unwrap();
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let end = find_header_end(&response).expect("response headers");
        let head = String::from_utf8_lossy(&response[..end]).to_string();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let mut map = BTreeMap::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                map.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
        (status, map, response[end + 4..].to_vec())
    }

    #[test]
    fn http_server_serves_qualified_package_names_as_one_encoded_segment() {
        let root = temp_dir("qualified-serve");
        std::fs::create_dir_all(&root).unwrap();
        let registry = Registry::open(&root).unwrap();
        let mut server = start(registry, None, "127.0.0.1:0", 8 * 1024 * 1024).unwrap();
        let addr = server.addr;

        let (status, _, body) = http(
            addr,
            "POST",
            "/api/v1/accounts",
            &[("Content-Type", "application/json")],
            br#"{"username":"alice","password":"password one"}"#,
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        let auth: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let token = auth["token"].as_str().unwrap().to_string();
        let auth_header = format!("Bearer {token}");

        let manifest = PackageManifest::parse(
            "[package]\nname = \"@morrowlang/raylib\"\nversion = \"0.1.0\"\nkind = \"library\"\n",
        )
        .unwrap();
        let mut builder = PackageBuilder::new(manifest);
        builder.add_bytes("bytecode/main.mbc", b"MORROWBC".to_vec());
        let directory = temp_dir("qualified-archive");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("qualified.mpk");
        builder.write(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_dir_all(directory);

        let (status, _, body) = http(
            addr,
            "POST",
            "/api/v1/packages",
            &[("Authorization", auth_header.as_str())],
            &bytes,
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));

        let (status, _, body) = http(
            addr,
            "GET",
            "/api/v1/packages/%40morrowlang%2Fraylib",
            &[],
            b"",
        );
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let detail: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(detail["name"], "@morrowlang/raylib");

        let (status, _, body) = http(
            addr,
            "GET",
            "/api/v1/packages/%40morrowlang%2Fraylib/0.1.0/download",
            &[],
            b"",
        );
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        assert_eq!(body, bytes);

        server.stop();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn http_server_serves_accounts_publishing_search_and_downloads() {
        let root = temp_dir("serve");
        std::fs::create_dir_all(&root).unwrap();
        let website = temp_dir("site");
        std::fs::create_dir_all(&website).unwrap();
        std::fs::write(website.join("index.html"), "<h1>Morrow</h1>").unwrap();
        let registry = Registry::open(&root).unwrap();
        let mut server = start(
            registry,
            Some(website.clone()),
            "127.0.0.1:0",
            8 * 1024 * 1024,
        )
        .unwrap();
        let addr = server.addr;

        let (status, _, body) = http(addr, "GET", "/api/v1/health", &[], b"");
        assert_eq!(status, 200);
        let health: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(health["status"], "ok");

        let (status, headers, _body) = http(addr, "OPTIONS", "/api/v1/packages", &[], b"");
        assert_eq!(status, 204);
        assert_eq!(
            headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("*")
        );

        let (status, _, body) = http(
            addr,
            "POST",
            "/api/v1/accounts",
            &[("Content-Type", "application/json")],
            br#"{"username":"alice","password":"password one"}"#,
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        let auth: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let token = auth["token"].as_str().unwrap().to_string();

        // Publishing without a token is refused.
        let (status, _, _) = http(addr, "POST", "/api/v1/packages", &[], &archive());
        assert_eq!(status, 401);
        // With a token it succeeds, and a duplicate is a conflict.
        let auth_header = format!("Bearer {token}");
        let (status, _, body) = http(
            addr,
            "POST",
            "/api/v1/packages",
            &[("Authorization", auth_header.as_str())],
            &archive(),
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        let (status, _, _) = http(
            addr,
            "POST",
            "/api/v1/packages",
            &[("Authorization", auth_header.as_str())],
            &archive(),
        );
        assert_eq!(status, 409);

        let (status, _, body) = http(addr, "GET", "/api/v1/packages?q=web", &[], b"");
        assert_eq!(status, 200);
        let search: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(search["total"], 1);
        assert_eq!(search["packages"][0]["name"], "webdemo");

        let (status, headers, body) = http(
            addr,
            "GET",
            "/api/v1/packages/webdemo/0.1.0/download",
            &[],
            b"",
        );
        assert_eq!(status, 200);
        assert_eq!(
            headers.get("content-type").map(String::as_str),
            Some("application/octet-stream")
        );
        assert_eq!(body, archive());

        let (status, _, body) = http(
            addr,
            "GET",
            "/api/v1/me",
            &[("Authorization", auth_header.as_str())],
            b"",
        );
        assert_eq!(status, 200);
        let me: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(me["packages"][0]["name"], "webdemo");

        // Static website and SPA fallback.
        let (status, _, body) = http(addr, "GET", "/", &[], b"");
        assert_eq!(status, 200);
        assert_eq!(body, b"<h1>Morrow</h1>");
        let (status, _, _) = http(addr, "GET", "/packages/webdemo", &[], b"");
        assert_eq!(status, 200);
        let (status, _, _) = http(addr, "GET", "/../../etc/passwd", &[], b"");
        assert!(status == 400 || status == 404);

        server.stop();
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(website);
    }
}
