//! The JSON-RPC message loop.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use morrow_semantics::CheckConfig;

use crate::features::{self, Document, TOKEN_MODIFIERS, TOKEN_TYPES};
use crate::json::{self, Json};
use crate::project::Project;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ManifestStamp {
    modified: Option<SystemTime>,
    len: u64,
}

const SERVER_NAME: &str = "morrow-lsp";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run_stdio() -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut server = Server::new(stdin.lock(), stdout.lock());
    server.run().map_err(|error| error.to_string())
}

pub struct Server<R: BufRead, W: Write> {
    reader: R,
    writer: W,
    documents: HashMap<String, Document>,
    workspace_library: bool,
    workspace_root: Option<PathBuf>,
    projects: HashMap<PathBuf, Project>,
    manifest_stamps: HashMap<PathBuf, Option<ManifestStamp>>,
    source_stamps: HashMap<PathBuf, Vec<(PathBuf, Option<SystemTime>, u64)>>,
    shutdown: bool,
}

impl<R: BufRead, W: Write> Server<R, W> {
    pub fn new(reader: R, writer: W) -> Self {
        Server {
            reader,
            writer,
            documents: HashMap::new(),
            workspace_library: false,
            workspace_root: None,
            projects: HashMap::new(),
            manifest_stamps: HashMap::new(),
            source_stamps: HashMap::new(),
            shutdown: false,
        }
    }

    pub fn run(&mut self) -> std::io::Result<()> {
        loop {
            let message = match read_message(&mut self.reader) {
                Ok(Some(message)) => message,
                Ok(None) => break,
                Err(error) => {
                    let _ = writeln!(self.writer, "morrow lsp: {error}");
                    let _ = self.writer.flush();
                    break;
                }
            };
            self.refresh_projects_if_changed();
            let method = message.get("method").and_then(Json::as_str).unwrap_or("");
            let id = message.get("id").cloned();
            if self.shutdown && method != "exit" {
                if let Some(id) = id {
                    self.send_error(&id, -32600, "the server is shutting down");
                }
                continue;
            }
            match method {
                "initialize" => {
                    let root_uri = message
                        .get("params")
                        .and_then(|params| {
                            params.get("rootUri").and_then(Json::as_str).or_else(|| {
                                params
                                    .get("workspaceFolders")
                                    .and_then(Json::as_array)
                                    .and_then(|folders| folders.first())
                                    .and_then(|folder| folder.get("uri"))
                                    .and_then(Json::as_str)
                            })
                        })
                        .map(str::to_string);
                    if let Some(root) = root_uri {
                        if let Some(path) = uri_path(&root) {
                            let path = PathBuf::from(path);
                            self.workspace_library = project_is_library(&path);
                            if path.exists() {
                                let root = self.load_project(&path);
                                self.workspace_root = Some(root);
                            }
                        }
                    }
                    if let Some(id) = id {
                        self.respond(&id, initialize_result());
                    }
                }
                "initialized" => {}
                "shutdown" => {
                    self.shutdown = true;
                    if let Some(id) = id {
                        self.respond(&id, Json::Null);
                    }
                }
                "exit" => break,
                "textDocument/didOpen" => self.did_open(&message),
                "textDocument/didChange" => self.did_change(&message),
                "textDocument/didClose" => self.did_close(&message),
                "textDocument/didSave" => self.did_save(&message),
                "textDocument/completion" => self.respond_at(id, &message, features::completion),
                "textDocument/hover" => self.respond_at(id, &message, features::hover),
                "textDocument/signatureHelp" => {
                    self.respond_at(id, &message, features::signature_help)
                }
                "textDocument/definition" => self.respond_at(id, &message, features::definition),
                "textDocument/documentSymbol" => {
                    self.respond_document(id, &message, features::document_symbols)
                }
                "textDocument/inlayHint" => {
                    self.respond_document(id, &message, features::inlay_hints)
                }
                "textDocument/semanticTokens/full" => {
                    self.respond_document(id, &message, features::semantic_tokens)
                }
                "workspace/didChangeWatchedFiles" => self.reload_projects(),
                "workspace/didChangeConfiguration" | "$/setTrace" | "$/cancelRequest" => {}
                "" => {
                    if let Some(id) = id {
                        self.send_error(&id, -32600, "missing method");
                    }
                }
                other => {
                    if let Some(id) = id {
                        // Method not found is correct, but a null result keeps a
                        // client that probes optional features from logging an
                        // error on every request.
                        let _ = other;
                        self.respond(&id, Json::Null);
                    }
                }
            }
        }
        Ok(())
    }

    fn manifest_stamp(root: &Path) -> Option<ManifestStamp> {
        let metadata = std::fs::metadata(root.join("morrow.toml")).ok()?;
        Some(ManifestStamp {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }

    fn source_stamp(root: &Path) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
        let mut files: Vec<(PathBuf, Option<SystemTime>, u64)> =
            morrow_semantics::source_files(root)
                .into_iter()
                .map(|path| {
                    let metadata = std::fs::metadata(&path).ok();
                    let modified = metadata.as_ref().and_then(|value| value.modified().ok());
                    let len = metadata.map(|value| value.len()).unwrap_or(0);
                    (path, modified, len)
                })
                .collect();
        files.sort_by(|left, right| left.0.cmp(&right.0));
        files
    }

    fn load_project(&mut self, root: &Path) -> PathBuf {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let project = Project::load(&root);
        self.manifest_stamps
            .insert(root.clone(), Self::manifest_stamp(&root));
        self.source_stamps
            .insert(root.clone(), Self::source_stamp(&root));
        self.projects.insert(root.clone(), project);
        root
    }

    /// Walk up from `path` to the nearest directory with `morrow.toml`.
    fn find_project_root(path: &Path) -> Option<PathBuf> {
        let start = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent()?.to_path_buf()
        };
        for ancestor in start.ancestors() {
            if ancestor.join("morrow.toml").is_file() {
                return Some(
                    std::fs::canonicalize(ancestor).unwrap_or_else(|_| ancestor.to_path_buf()),
                );
            }
        }
        None
    }

    fn project_root_for_uri(&mut self, uri: &str) -> Option<PathBuf> {
        let path = uri_path(uri)?;
        let path = PathBuf::from(path);
        let root = Self::find_project_root(&path).or_else(|| {
            self.workspace_root
                .clone()
                .filter(|root| path.starts_with(root) && root.join("morrow.toml").is_file())
        })?;
        if !self.projects.contains_key(&root) {
            self.load_project(&root);
        }
        Some(root)
    }

    fn refresh_projects_if_changed(&mut self) {
        let mut roots: Vec<PathBuf> = self.projects.keys().cloned().collect();
        if let Some(root) = self.workspace_root.clone() {
            if !roots.contains(&root) && root.join("morrow.toml").is_file() {
                roots.push(root);
            }
        }
        let mut changed = false;
        for root in roots {
            let current = Self::manifest_stamp(&root);
            let current_sources = Self::source_stamp(&root);
            if self.manifest_stamps.get(&root) != Some(&current)
                || self.source_stamps.get(&root) != Some(&current_sources)
            {
                self.load_project(&root);
                changed = true;
            }
        }
        if changed {
            self.rebuild_open_documents();
        }
    }

    fn reload_projects(&mut self) {
        let mut roots: Vec<PathBuf> = self.projects.keys().cloned().collect();
        if let Some(root) = self.workspace_root.clone() {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        for root in roots {
            if root.join("morrow.toml").is_file() {
                self.load_project(&root);
            }
        }
        self.rebuild_open_documents();
    }

    fn rebuild_open_documents(&mut self) {
        let mut documents: Vec<(String, String)> = self
            .documents
            .values()
            .map(|document| (document.uri.clone(), document.source.clone()))
            .collect();
        documents.sort_by(|left, right| left.0.cmp(&right.0));
        for (uri, text) in documents {
            let document = self.build_document(&uri, text);
            self.publish(&document);
            self.documents.insert(uri, document);
        }
    }

    fn build_document(&mut self, uri: &str, text: String) -> Document {
        let root = self.project_root_for_uri(uri);
        let path = uri.strip_prefix("file://").map(PathBuf::from);
        let project_relative = root
            .as_deref()
            .and_then(|root| self.projects.get(root))
            .and_then(|project| project.sources.as_ref())
            .and_then(|sources| path.as_deref().and_then(|path| sources.file_by_path(path)))
            .map(|file| file.relative_path.clone());
        let non_entry_project_file = matches!(
            project_relative.as_deref(),
            Some(relative)
                if relative != "src/main.morrow"
                    && relative != "main.morrow"
                    && relative != "src/lib.morrow"
                    && relative != "lib.morrow"
        );
        let library = self.workspace_library
            || uri.ends_with("lib.morrow")
            || non_entry_project_file
            || root.as_deref().is_some_and(project_is_library);
        let (modules, config, extra_diagnostics) = root
            .as_deref()
            .and_then(|root| self.projects.get(root))
            .map(|project| {
                let config = path
                    .as_deref()
                    .map(|path| project.config_for_path(path))
                    .unwrap_or_else(|| CheckConfig {
                        oop_mode: project.mode,
                        current_file: None,
                        current_package: None,
                    });
                let extra = path
                    .as_deref()
                    .map(|path| project.diagnostics_for_path(path))
                    .unwrap_or_default();
                (project.modules.clone(), config, extra)
            })
            .unwrap_or_else(|| (Vec::new(), CheckConfig::default(), Vec::new()));
        Document::new_with_project(
            uri.to_string(),
            text,
            library,
            modules,
            config,
            extra_diagnostics,
        )
    }

    fn did_open(&mut self, message: &Json) {
        let Some(params) = message.get("params") else {
            return;
        };
        let Some(document) = params.get("textDocument") else {
            return;
        };
        let Some(uri) = document.get("uri").and_then(Json::as_str) else {
            return;
        };
        let Some(text) = document.get("text").and_then(Json::as_str) else {
            return;
        };
        let document = self.build_document(uri, text.to_string());
        self.publish(&document);
        self.documents.insert(uri.to_string(), document);
    }

    fn did_change(&mut self, message: &Json) {
        let Some(uri) = self.uri(message) else {
            return;
        };
        let Some(params) = message.get("params") else {
            return;
        };
        let Some(changes) = params.get("contentChanges").and_then(Json::as_array) else {
            return;
        };
        let Some(change) = changes.last() else {
            return;
        };
        let Some(text) = change.get("text").and_then(Json::as_str) else {
            return;
        };
        let document = self.build_document(&uri, text.to_string());
        self.publish(&document);
        self.documents.insert(uri, document);
    }

    fn did_close(&mut self, message: &Json) {
        let Some(uri) = self.uri(message) else {
            return;
        };
        self.documents.remove(&uri);
        self.send(&Json::object(vec![
            ("method", Json::text("textDocument/publishDiagnostics")),
            (
                "params",
                Json::object(vec![
                    ("uri", Json::text(uri)),
                    ("diagnostics", Json::Array(Vec::new())),
                ]),
            ),
        ]));
    }

    fn did_save(&mut self, message: &Json) {
        let Some(uri) = self.uri(message) else {
            return;
        };
        if let Some(path) = uri_path(&uri).map(PathBuf::from) {
            if let Some(root) = Self::find_project_root(&path) {
                self.load_project(&root);
                self.rebuild_open_documents();
                return;
            }
        }
        if let Some(document) = self.documents.get(&uri) {
            let publish = features::diagnostics_publish(document);
            self.send(&Json::object(vec![
                ("method", Json::text("textDocument/publishDiagnostics")),
                ("params", publish),
            ]));
        }
    }

    fn uri(&self, message: &Json) -> Option<String> {
        message
            .get("params")?
            .get("textDocument")?
            .get("uri")?
            .as_str()
            .map(str::to_string)
    }

    fn position(document: &Document, message: &Json) -> Option<usize> {
        message
            .get("params")?
            .get("position")
            .map(|position| document.offset_at(position))
    }

    fn respond_at(
        &mut self,
        id: Option<Json>,
        message: &Json,
        feature: impl Fn(&Document, usize) -> Json,
    ) {
        let Some(id) = id else {
            return;
        };
        let Some(uri) = self.uri(message) else {
            return;
        };
        let Some(document) = self.documents.get(&uri) else {
            return;
        };
        let Some(offset) = Self::position(document, message) else {
            return;
        };
        let result = feature(document, offset);
        self.respond(&id, result);
    }

    fn respond_document(
        &mut self,
        id: Option<Json>,
        message: &Json,
        feature: impl Fn(&Document) -> Json,
    ) {
        let Some(id) = id else {
            return;
        };
        let Some(uri) = self.uri(message) else {
            return;
        };
        let Some(document) = self.documents.get(&uri) else {
            return;
        };
        let result = feature(document);
        self.respond(&id, result);
    }

    fn publish(&mut self, document: &Document) {
        self.send(&Json::object(vec![
            ("method", Json::text("textDocument/publishDiagnostics")),
            ("params", features::diagnostics_publish(document)),
        ]));
    }

    fn respond(&mut self, id: &Json, result: Json) {
        self.send(&Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("id", id.clone()),
            ("result", result),
        ]));
    }

    fn send_error(&mut self, id: &Json, code: i64, message: &str) {
        self.send(&Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("id", id.clone()),
            (
                "error",
                Json::object(vec![
                    ("code", Json::Int(code)),
                    ("message", Json::text(message)),
                ]),
            ),
        ]));
    }

    fn send(&mut self, message: &Json) {
        let text = message.to_string();
        let _ = write!(
            self.writer,
            "Content-Length: {}\r\n\r\n{}",
            text.len(),
            text
        );
        let _ = self.writer.flush();
    }
}

fn initialize_result() -> Json {
    Json::object(vec![
        (
            "capabilities",
            Json::object(vec![
                ("positionEncoding", Json::text("utf-16")),
                (
                    "textDocumentSync",
                    Json::object(vec![
                        ("openClose", Json::Bool(true)),
                        ("change", Json::Int(1)),
                        (
                            "save",
                            Json::object(vec![("includeText", Json::Bool(false))]),
                        ),
                    ]),
                ),
                (
                    "completionProvider",
                    Json::object(vec![
                        (
                            "triggerCharacters",
                            Json::Array(vec![Json::text("."), Json::text(":"), Json::text("@")]),
                        ),
                        ("resolveProvider", Json::Bool(false)),
                    ]),
                ),
                ("hoverProvider", Json::Bool(true)),
                (
                    "signatureHelpProvider",
                    Json::object(vec![(
                        "triggerCharacters",
                        Json::Array(vec![Json::text("("), Json::text(",")]),
                    )]),
                ),
                ("definitionProvider", Json::Bool(true)),
                ("documentSymbolProvider", Json::Bool(true)),
                ("inlayHintProvider", Json::Bool(true)),
                (
                    "semanticTokensProvider",
                    Json::object(vec![
                        (
                            "legend",
                            Json::object(vec![
                                (
                                    "tokenTypes",
                                    Json::Array(
                                        TOKEN_TYPES.iter().map(|name| Json::text(*name)).collect(),
                                    ),
                                ),
                                (
                                    "tokenModifiers",
                                    Json::Array(
                                        TOKEN_MODIFIERS
                                            .iter()
                                            .map(|name| Json::text(*name))
                                            .collect(),
                                    ),
                                ),
                            ]),
                        ),
                        ("full", Json::Bool(true)),
                        ("range", Json::Bool(false)),
                    ]),
                ),
            ]),
        ),
        (
            "serverInfo",
            Json::object(vec![
                ("name", Json::text(SERVER_NAME)),
                ("version", Json::text(SERVER_VERSION)),
            ]),
        ),
    ])
}

fn read_message<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Json>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = Some(value.trim().parse::<usize>().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid Content-Length")
            })?);
        }
    }
    let Some(length) = length else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "missing Content-Length header",
        ));
    };
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let text = String::from_utf8(body)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "body is not UTF-8"))?;
    let message = json::parse(&text)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    Ok(Some(message))
}

fn uri_path(uri: &str) -> Option<String> {
    let path = uri.strip_prefix("file://")?;
    let mut bytes = Vec::new();
    let raw = path.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' && index + 2 < raw.len() {
            let hex = std::str::from_utf8(&raw[index + 1..index + 3]).ok()?;
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                bytes.push(byte);
                index += 3;
                continue;
            }
        }
        bytes.push(raw[index]);
        index += 1;
    }
    let mut decoded = String::from_utf8(bytes).ok()?;
    // Windows file URIs are `file:///C:/...`; the path must not keep the
    // leading slash before the drive letter, or project lookup fails.
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        decoded.remove(0);
    }
    Some(decoded)
}

fn project_is_library(path: &std::path::Path) -> bool {
    let manifest = path.join("morrow.toml");
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return false;
    };
    text.lines().any(|line| {
        let line = line.trim();
        line.starts_with("kind")
            && (line.contains("\"library\"")
                || line.contains("\"native-library\"")
                || line.contains("\"toolchain\""))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(message: &Json) -> String {
        let text = message.to_string();
        format!("Content-Length: {}\r\n\r\n{text}", text.len())
    }

    fn request(id: i64, method: &str, params: Json) -> Json {
        Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("id", Json::Int(id)),
            ("method", Json::text(method)),
            ("params", params),
        ])
    }

    #[test]
    fn decodes_windows_file_uris_for_project_lookup() {
        assert_eq!(
            uri_path("file:///C%3A/Users/Dev/MorrowGame/src/main.morrow").as_deref(),
            Some("C:/Users/Dev/MorrowGame/src/main.morrow")
        );
        assert_eq!(
            uri_path("file:///c:/Users/Dev/MorrowGame/src/main.morrow").as_deref(),
            Some("c:/Users/Dev/MorrowGame/src/main.morrow")
        );
        assert_eq!(
            uri_path("file:///home/dev/MorrowGame/src/main.morrow").as_deref(),
            Some("/home/dev/MorrowGame/src/main.morrow")
        );
    }

    #[test]
    fn answers_initialize_diagnostics_and_completion() {
        let mut input = String::new();
        input.push_str(&framed(&request(1, "initialize", Json::object(vec![]))));
        input.push_str(&framed(&Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("method", Json::text("textDocument/didOpen")),
            (
                "params",
                Json::object(vec![(
                    "textDocument",
                    Json::object(vec![
                        ("uri", Json::text("file:///demo.morrow")),
                        (
                            "text",
                            Json::text("fn main() {\n    let name = \"Ada\"\n    name.\n}\n"),
                        ),
                    ]),
                )]),
            ),
        ])));
        input.push_str(&framed(&request(
            2,
            "textDocument/completion",
            Json::object(vec![
                (
                    "textDocument",
                    Json::object(vec![("uri", Json::text("file:///demo.morrow"))]),
                ),
                (
                    "position",
                    Json::object(vec![("line", Json::Int(2)), ("character", Json::Int(9))]),
                ),
            ]),
        )));
        input.push_str(&framed(&request(3, "shutdown", Json::Null)));

        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input), &mut output);
            server.run().unwrap();
        }
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("publishDiagnostics"), "{output}");
        assert!(output.contains("\"trim\""), "{output}");
        assert!(output.contains("semanticTokensProvider"), "{output}");
    }

    fn parse_output(output: &[u8]) -> Vec<Json> {
        let text = String::from_utf8_lossy(output);
        let mut messages = Vec::new();
        let mut rest = text.as_ref();
        while let Some(index) = rest.find("Content-Length:") {
            let after = &rest[index + "Content-Length:".len()..];
            let Some(end_header) = after.find("\r\n\r\n") else {
                break;
            };
            let length: usize = after[..end_header]
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .parse()
                .unwrap_or(0);
            let body_start = end_header + 4;
            if after.len() < body_start + length {
                break;
            }
            if let Ok(message) = json::parse(&after[body_start..body_start + length]) {
                messages.push(message);
            }
            rest = &after[body_start + length..];
        }
        messages
    }

    fn diagnostics_for(messages: &[Json], uri: &str) -> Vec<Json> {
        let mut latest: Vec<Json> = Vec::new();
        for message in messages {
            if message.get("method").and_then(Json::as_str)
                != Some("textDocument/publishDiagnostics")
            {
                continue;
            }
            let Some(params) = message.get("params") else {
                continue;
            };
            if params.get("uri").and_then(Json::as_str) != Some(uri) {
                continue;
            }
            latest = params
                .get("diagnostics")
                .and_then(Json::as_array)
                .map(|items| items.to_vec())
                .unwrap_or_default();
        }
        latest
    }

    fn response_for(messages: &[Json], id: i64) -> Option<Json> {
        messages
            .iter()
            .find(|message| message.get("id").and_then(Json::as_i64) == Some(id))
            .and_then(|message| message.get("result").cloned())
    }

    fn lsp_project_fixture(tag: &str) -> (PathBuf, impl Fn(bool) -> String) {
        let root =
            std::env::temp_dir().join(format!("morrow-lsp-server-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dep = root.join("libs/raylib");
        std::fs::create_dir_all(dep.join("headers")).unwrap();
        std::fs::write(
            dep.join("morrow.toml"),
            "[package]\nname = \"raylib\"\nversion = \"0.1.0\"\nkind = \"native-library\"\n",
        )
        .unwrap();
        std::fs::write(
            dep.join("headers/raylib.h"),
            r#"#ifndef RAYLIB_H
#define RAYLIB_H
typedef struct Vector2 {
    float x;
    float y;
} Vector2;
typedef enum {
    KEY_ESCAPE = 256,
} Key;
typedef struct Color {
    unsigned char r;
    unsigned char g;
    unsigned char b;
    unsigned char a;
} Color;
#define LIGHTGRAY CLITERAL(Color){ 200, 200, 200, 255 }
// Initializes the window.
RLAPI void InitWindow(int width, int height, const char *title);
#endif
"#,
        )
        .unwrap();
        let shapes = root.join("libs/shapes");
        std::fs::create_dir_all(shapes.join("src")).unwrap();
        std::fs::write(
            shapes.join("morrow.toml"),
            "[package]\nname = \"shapes\"\nversion = \"0.1.0\"\nkind = \"library\"\n",
        )
        .unwrap();
        std::fs::write(
            shapes.join("src/lib.morrow"),
            r#"/** Width and height of a rectangle. */
pub type Rect = { w: Float, h: Float }

pub extend Rect {
    /** Area of the rectangle. */
    pub fn area(self: view Rect) -> Float = self.w * self.h
}

/** Shape kind. */
pub enum Kind {
    Square,
    Circle,
}

/** Version number. */
pub const VERSION: Int = 2
"#,
        )
        .unwrap();
        let manifest = |with_dependency: bool| {
            if with_dependency {
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nraylib = { path = \"libs/raylib\" }\nshapes = { path = \"libs/shapes\" }\n".to_string()
            } else {
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkind = \"application\"\n"
                    .to_string()
            }
        };
        std::fs::write(root.join("morrow.toml"), manifest(true)).unwrap();
        (root, manifest)
    }

    fn did_open_message(uri: &str, text: &str) -> Json {
        Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("method", Json::text("textDocument/didOpen")),
            (
                "params",
                Json::object(vec![(
                    "textDocument",
                    Json::object(vec![
                        ("uri", Json::text(uri)),
                        ("languageId", Json::text("morrow")),
                        ("version", Json::Int(1)),
                        ("text", Json::text(text)),
                    ]),
                )]),
            ),
        ])
    }

    fn did_change_message(uri: &str, text: &str) -> Json {
        Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("method", Json::text("textDocument/didChange")),
            (
                "params",
                Json::object(vec![
                    (
                        "textDocument",
                        Json::object(vec![("uri", Json::text(uri)), ("version", Json::Int(2))]),
                    ),
                    (
                        "contentChanges",
                        Json::Array(vec![Json::object(vec![("text", Json::text(text))])]),
                    ),
                ]),
            ),
        ])
    }

    fn did_save_message(uri: &str) -> Json {
        Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("method", Json::text("textDocument/didSave")),
            (
                "params",
                Json::object(vec![(
                    "textDocument",
                    Json::object(vec![("uri", Json::text(uri))]),
                )]),
            ),
        ])
    }

    fn at_request(id: i64, method: &str, uri: &str, line: i64, character: i64) -> Json {
        request(
            id,
            method,
            Json::object(vec![
                ("textDocument", Json::object(vec![("uri", Json::text(uri))])),
                (
                    "position",
                    Json::object(vec![
                        ("line", Json::Int(line)),
                        ("character", Json::Int(character)),
                    ]),
                ),
            ]),
        )
    }

    #[test]
    fn imports_complete_hover_and_signature_help_for_c_library() {
        let (root, _) = lsp_project_fixture("imports");
        let uri = format!("file://{}/src/main.morrow", root.display());
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        let aliased = "use raylib as rl\nfn main() {\n    rl.InitWindow(800, 600, \"Demo\")\n    let v = rl.Vector2 { x: 1.0, y: 2.0 }\n    print(v.x)\n    print(rl.LIGHTGRAY.r)\n    print(rl.KEY_ESCAPE)\n}\n";
        input.push_str(&framed(&did_open_message(&uri, aliased)));
        input.push_str(&framed(&at_request(2, "textDocument/hover", &uri, 2, 8)));
        input.push_str(&framed(&at_request(
            3,
            "textDocument/signatureHelp",
            &uri,
            2,
            18,
        )));
        let field_probe =
            "use raylib as rl\nfn main() {\n    let v = rl.Vector2 { x: 1.0, y: 2.0 }\n    v.\n}\n";
        input.push_str(&framed(&did_change_message(&uri, field_probe)));
        input.push_str(&framed(&at_request(
            4,
            "textDocument/completion",
            &uri,
            3,
            6,
        )));
        let probe = "use raylib as rl\nfn main() {\n    rl.\n}\n";
        input.push_str(&framed(&did_change_message(&uri, probe)));
        input.push_str(&framed(&at_request(
            5,
            "textDocument/completion",
            &uri,
            2,
            7,
        )));
        let unqualified = "use raylib\nfn main() {\n    InitWindow(800, 600, \"Demo\")\n    let v = Vector2 { x: 1.0, y: 2.0 }\n    print(v.x)\n    print(LIGHTGRAY.r)\n    print(KEY_ESCAPE)\n}\n";
        input.push_str(&framed(&did_change_message(&uri, unqualified)));
        input.push_str(&framed(&did_save_message(&uri)));
        let unqualified_probe = "use raylib\nfn main() {\n    pr\n}\n";
        input.push_str(&framed(&did_change_message(&uri, unqualified_probe)));
        input.push_str(&framed(&at_request(
            6,
            "textDocument/completion",
            &uri,
            2,
            6,
        )));
        let aliased_only = "use raylib as rl\nfn main() {\n    InitWindow(1, 2, \"x\")\n}\n";
        input.push_str(&framed(&did_change_message(&uri, aliased_only)));
        input.push_str(&framed(&did_save_message(&uri)));
        input.push_str(&framed(&request(7, "shutdown", Json::Null)));

        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let output_text = String::from_utf8_lossy(&output).to_string();
        let messages = parse_output(&output);

        // Alias document: no diagnostics, hover and signature include C docs/params.
        let open_diag = diagnostics_for(&messages[..messages.len().min(4)], &uri);
        assert!(open_diag.is_empty(), "{open_diag:?}\n{output_text}");
        let hover = response_for(&messages, 2).expect("hover result");
        let hover_text = hover.to_string();
        assert!(hover_text.contains("InitWindow"), "{hover_text}");
        assert!(
            hover_text.contains("Initializes the window"),
            "{hover_text}"
        );
        let signature = response_for(&messages, 3).expect("signature result");
        let signature_text = signature.to_string();
        assert!(signature_text.contains("InitWindow"), "{signature_text}");
        assert!(signature_text.contains("width: Int"), "{signature_text}");
        assert!(signature_text.contains("title: Text"), "{signature_text}");
        let field_completion = response_for(&messages, 4).expect("field completion");
        let field_text = field_completion.to_string();
        assert!(field_text.contains("\"label\":\"x\""), "{field_text}");
        let alias_completion = response_for(&messages, 5).expect("alias completion");
        let alias_text = alias_completion.to_string();
        assert!(
            alias_text.contains("\"label\":\"InitWindow\""),
            "{alias_text}"
        );
        assert!(
            alias_text.contains("\"label\":\"LIGHTGRAY\""),
            "{alias_text}"
        );
        assert!(alias_text.contains("\"label\":\"Vector2\""), "{alias_text}");
        assert!(
            alias_text.contains("Initializes the window"),
            "{alias_text}"
        );
        let top_completion = response_for(&messages, 6).expect("top completion");
        let top_text = top_completion.to_string();
        assert!(top_text.contains("\"label\":\"InitWindow\""), "{top_text}");
        assert!(top_text.contains("\"label\":\"LIGHTGRAY\""), "{top_text}");
        assert!(top_text.contains("\"label\":\"Vector2\""), "{top_text}");
        assert!(top_text.contains("KEY_ESCAPE"), "{top_text}");

        // Unqualified import is clean when saved; alias-only import rejects a bare name.
        let publishes: Vec<(usize, &Json)> = messages
            .iter()
            .enumerate()
            .filter(|(_, message)| {
                message.get("method").and_then(Json::as_str)
                    == Some("textDocument/publishDiagnostics")
                    && message
                        .get("params")
                        .and_then(|params| params.get("uri"))
                        .and_then(Json::as_str)
                        == Some(uri.as_str())
            })
            .collect();
        let has_empty = publishes
            .iter()
            .any(|(index, _)| diagnostics_at(&messages, *index, &uri).is_empty());
        assert!(has_empty, "{output_text}");
        let (last_publish, _) = *publishes.last().unwrap();
        let alias_only_diag = diagnostics_at(&messages, last_publish, &uri);
        assert!(!alias_only_diag.is_empty(), "{output_text}");
        assert!(
            alias_only_diag.iter().any(|diagnostic| {
                diagnostic
                    .get("message")
                    .and_then(Json::as_str)
                    .is_some_and(|message| message.contains("InitWindow"))
            }),
            "{alias_only_diag:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn diagnostics_at(messages: &[Json], index: usize, uri: &str) -> Vec<Json> {
        let message = &messages[index];
        assert_eq!(
            message.get("method").and_then(Json::as_str),
            Some("textDocument/publishDiagnostics")
        );
        let params = message.get("params").unwrap();
        assert_eq!(params.get("uri").and_then(Json::as_str), Some(uri));
        params
            .get("diagnostics")
            .and_then(Json::as_array)
            .map(|items| items.to_vec())
            .unwrap_or_default()
    }

    #[test]
    fn completes_native_library_methods_fields_and_enums() {
        let (root, _) = lsp_project_fixture("native");
        let uri = format!("file://{}/src/main.morrow", root.display());
        let clean = "use shapes as g\nfn main() {\n    let r = g.Rect { w: 3.0, h: 4.0 }\n    print(r.area())\n    print(g.Kind.Circle)\n}\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, clean)));
        input.push_str(&framed(&at_request(2, "textDocument/hover", &uri, 3, 13)));
        let probe =
            "use shapes as g\nfn main() {\n    let r = g.Rect { w: 3.0, h: 4.0 }\n    r.\n}\n";
        input.push_str(&framed(&did_change_message(&uri, probe)));
        input.push_str(&framed(&at_request(
            3,
            "textDocument/completion",
            &uri,
            3,
            6,
        )));
        let enum_probe = "use shapes as g\nfn main() {\n    g.Kind.\n}\n";
        input.push_str(&framed(&did_change_message(&uri, enum_probe)));
        input.push_str(&framed(&at_request(
            4,
            "textDocument/completion",
            &uri,
            2,
            11,
        )));
        let unqualified_enum_probe = "use shapes\nfn main() {\n    Kind.\n}\n";
        input.push_str(&framed(&did_change_message(&uri, unqualified_enum_probe)));
        input.push_str(&framed(&at_request(
            6,
            "textDocument/completion",
            &uri,
            2,
            9,
        )));
        let unqualified = "use shapes\nfn main() {\n    let r = Rect { w: 3.0, h: 4.0 }\n    print(r.area())\n    print(Kind.Circle)\n}\n";
        input.push_str(&framed(&did_change_message(&uri, unqualified)));
        input.push_str(&framed(&did_save_message(&uri)));
        input.push_str(&framed(&request(5, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let output_text = String::from_utf8_lossy(&output).to_string();
        let messages = parse_output(&output);
        let publishes: Vec<&Json> = messages
            .iter()
            .filter(|message| {
                message.get("method").and_then(Json::as_str)
                    == Some("textDocument/publishDiagnostics")
                    && message
                        .get("params")
                        .and_then(|params| params.get("uri"))
                        .and_then(Json::as_str)
                        == Some(uri.as_str())
            })
            .collect();
        let open_diag = publishes
            .first()
            .map(|message| {
                message
                    .get("params")
                    .and_then(|params| params.get("diagnostics"))
                    .and_then(Json::as_array)
                    .map(|items| items.to_vec())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        assert!(open_diag.is_empty(), "{open_diag:?}\n{output_text}");
        let hover = response_for(&messages, 2)
            .expect("method hover")
            .to_string();
        assert!(hover.contains("area"), "{hover}");
        assert!(hover.contains("Area of the rectangle"), "{hover}");
        let method_completion = response_for(&messages, 3)
            .expect("method completion")
            .to_string();
        assert!(
            method_completion.contains("\"label\":\"area\""),
            "{method_completion}"
        );
        assert!(
            method_completion.contains("\"label\":\"w\""),
            "{method_completion}"
        );
        assert!(
            method_completion.contains("\"label\":\"h\""),
            "{method_completion}"
        );
        let enum_completion = response_for(&messages, 4)
            .expect("enum completion")
            .to_string();
        assert!(
            enum_completion.contains("\"label\":\"Circle\""),
            "{enum_completion}"
        );
        assert!(
            enum_completion.contains("\"label\":\"Square\""),
            "{enum_completion}"
        );
        let unqualified_completion = response_for(&messages, 6)
            .expect("unqualified enum completion")
            .to_string();
        assert!(
            unqualified_completion.contains("\"label\":\"Circle\""),
            "{unqualified_completion}"
        );
        let last_diag = publishes
            .last()
            .map(|message| {
                message
                    .get("params")
                    .and_then(|params| params.get("diagnostics"))
                    .and_then(Json::as_array)
                    .map(|items| items.to_vec())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        assert!(last_diag.is_empty(), "{last_diag:?}\n{output_text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reloads_project_when_morrow_toml_changes() {
        let (root, manifest) = lsp_project_fixture("reload");
        // Start with no dependencies.
        std::fs::write(root.join("morrow.toml"), manifest(false)).unwrap();
        let uri = format!("file://{}/src/main.morrow", root.display());
        let source = "use raylib\nfn main() {\n    InitWindow(800, 600, \"Demo\")\n}\n";
        let mut server = Server::new(std::io::Cursor::new(Vec::new()), Vec::new());
        server.load_project(&root);
        let document = server.build_document(&uri, source.to_string());
        assert!(features::diagnostics(&document)
            .to_string()
            .contains("raylib"));
        server.documents.insert(uri.clone(), document);

        // Editing morrow.toml adds the dependency; the next loop tick reloads it.
        std::fs::write(root.join("morrow.toml"), manifest(true)).unwrap();
        server.refresh_projects_if_changed();
        let document = server.documents.get(&uri).expect("document rebuilt");
        let diagnostics = features::diagnostics(document);
        assert!(
            diagnostics.as_array().is_some_and(|items| items.is_empty()),
            "{diagnostics}"
        );
        let completion = features::completion(document, source.find("InitWindow").unwrap() + 2);
        assert!(completion.to_string().contains("\"label\":\"InitWindow\""));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn watched_files_notification_reloads_without_stat_change() {
        let (root, manifest) = lsp_project_fixture("watched");
        std::fs::write(root.join("morrow.toml"), manifest(false)).unwrap();
        let uri = format!("file://{}/src/main.morrow", root.display());
        let source = "use raylib\nfn main() {\n    InitWindow(800, 600, \"Demo\")\n}\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, source)));
        input.push_str(&framed(&Json::object(vec![
            ("jsonrpc", Json::text("2.0")),
            ("method", Json::text("workspace/didChangeWatchedFiles")),
            (
                "params",
                Json::object(vec![(
                    "changes",
                    Json::Array(vec![Json::object(vec![
                        (
                            "uri",
                            Json::text(format!("file://{}/morrow.toml", root.display())),
                        ),
                        ("type", Json::Int(2)),
                    ])]),
                )]),
            ),
        ])));
        input.push_str(&framed(&request(2, "shutdown", Json::Null)));
        // The manifest already changed before the server reads the notification.
        std::fs::write(root.join("morrow.toml"), manifest(true)).unwrap();
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let diagnostics = diagnostics_for(&messages, &uri);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn oop_lsp_fixture(label: &str, mode: Option<&str>) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("morrow-lsp-oop-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        let language = mode
            .map(|mode| format!("\n[language]\noop_mode = \"{mode}\"\n"))
            .unwrap_or_default();
        std::fs::write(
            root.join("morrow.toml"),
            format!(
                "[package]\nname = \"{label}\"\nversion = \"0.1.0\"\nkind = \"application\"\n{language}"
            ),
        )
        .unwrap();
        root
    }

    fn write_source(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn project_non_entry_files_do_not_require_main() {
        let root = oop_lsp_fixture("entry-main-lsp", Some("project"));
        write_source(
            &root,
            "src/entities/player.morrow",
            "package game.entities\n\npub type Player = { pub health: Int }\n",
        );
        let player_uri = format!(
            "file://{}/src/entities/player.morrow",
            root.display()
        );
        let main_uri = format!("file://{}/src/main.morrow", root.display());
        let mut server = Server::new(std::io::Cursor::new(Vec::new()), Vec::new());
        server.load_project(&root);
        let player = server.build_document(
            &player_uri,
            "package game.entities\n\npub type Player = { pub health: Int }\n".to_string(),
        );
        assert!(
            player.analysis.diagnostics.is_empty(),
            "{:?}",
            player.analysis.diagnostics
        );
        let no_main = "package game\n\npub type Other = { pub health: Int }\n";
        let main = server.build_document(&main_uri, no_main.to_string());
        assert!(
            main.analysis
                .diagnostics
                .iter()
                .any(|diagnostic| format!("{diagnostic:?}").contains("T001")),
            "{:?}",
            main.analysis.diagnostics
        );
        let valid = "package game\n\nfn main() {}\n";
        let main = server.build_document(&main_uri, valid.to_string());
        assert!(
            main.analysis.diagnostics.is_empty(),
            "{:?}",
            main.analysis.diagnostics
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_mode_lsp_completion_and_definition() {
        let root = oop_lsp_fixture("project-lsp", Some("project"));
        write_source(
            &root,
            "src/entities/player.morrow",
            "package game.entities\n\npub type Player = { pub health: Int }\n",
        );
        let uri = format!("file://{}/src/main.morrow", root.display());
        let valid = "package game\n\nfn main() {\n    let p = Player { health: 1 }\n    print(p.health)\n}\n";
        std::fs::write(root.join("src/main.morrow"), valid).unwrap();
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, valid)));
        input.push_str(&framed(&at_request(
            2,
            "textDocument/completion",
            &uri,
            3,
            13,
        )));
        input.push_str(&framed(&at_request(
            3,
            "textDocument/definition",
            &uri,
            3,
            14,
        )));
        input.push_str(&framed(&request(4, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let open_completion = response_for(&messages, 2).expect("completion");
        assert!(
            open_completion.to_string().contains("\"label\":\"Player\""),
            "{open_completion}"
        );
        let definition = response_for(&messages, 3).expect("definition");
        assert!(
            definition.to_string().contains("entities/player.morrow"),
            "{definition}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lsp_reloads_when_project_source_file_changes() {
        let root = oop_lsp_fixture("reload-source-lsp", Some("project"));
        write_source(
            &root,
            "src/player.morrow",
            "package game\n\npub type Player = { pub health: Int }\n",
        );
        let uri = format!("file://{}/src/main.morrow", root.display());
        let probe = "package game\n\nfn main() {\n    let p = Pl\n}\n";
        let mut server = Server::new(std::io::Cursor::new(Vec::new()), Vec::new());
        server.load_project(&root);
        let document = server.build_document(&uri, probe.to_string());
        let completion = features::completion(&document, probe.find("Pl").unwrap() + 2);
        assert!(
            completion.to_string().contains("\"label\":\"Player\""),
            "{completion}"
        );
        server.documents.insert(uri.clone(), document);

        write_source(
            &root,
            "src/player.morrow",
            "package game\n\npub type HeroCharacter = { pub health: Int }\n",
        );
        server.refresh_projects_if_changed();
        let document = server.documents.get(&uri).expect("document rebuilt");
        let completion = features::completion(document, probe.find("Pl").unwrap() + 2);
        let text = completion.to_string();
        assert!(text.contains("\"label\":\"HeroCharacter\""), "{text}");
        assert!(!text.contains("\"label\":\"Player\""), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_mode_lsp_requires_explicit_file_imports() {
        let root = oop_lsp_fixture("file-lsp", Some("file"));
        write_source(
            &root,
            "src/entities/player.morrow",
            "pub type Player = { pub health: Int }\n",
        );
        let uri = format!("file://{}/src/main.morrow", root.display());
        let no_import = "fn main() {\n    let p = Pl\n}\n";
        let with_import = "import entities.*\n\nfn main() {\n    let p = Pl\n}\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, no_import)));
        input.push_str(&framed(&at_request(
            2,
            "textDocument/completion",
            &uri,
            1,
            14,
        )));
        input.push_str(&framed(&did_change_message(&uri, with_import)));
        input.push_str(&framed(&at_request(
            3,
            "textDocument/completion",
            &uri,
            3,
            14,
        )));
        input.push_str(&framed(&did_save_message(&uri)));
        input.push_str(&framed(&request(4, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let without = response_for(&messages, 2).expect("completion without import");
        assert!(
            !without.to_string().contains("\"label\":\"Player\""),
            "{without}"
        );
        let with = response_for(&messages, 3).expect("completion with import");
        assert!(with.to_string().contains("\"label\":\"Player\""), "{with}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hybrid_lsp_package_alias_completion_and_visibility_diagnostic() {
        let root = oop_lsp_fixture("hybrid-lsp", None);
        write_source(
            &root,
            "src/entities/player.morrow",
            "package game.entities\n\npub type Player = { pub health: Int }\npub fn playerName() -> Text = \"p\"\npub(package) fn secret() -> Int = 3\n",
        );
        let uri = format!("file://{}/src/main.morrow", root.display());
        let probe =
            "package game\n\nimport game.entities as entities\n\nfn main() {\n    entities.\n}\n";
        let invalid = "package game\n\nimport game.entities as entities\n\nfn main() {\n    print(entities.secret())\n}\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_change_message(&uri, probe)));
        input.push_str(&framed(&did_open_message(&uri, probe)));
        input.push_str(&framed(&at_request(
            2,
            "textDocument/completion",
            &uri,
            5,
            13,
        )));
        input.push_str(&framed(&did_change_message(&uri, invalid)));
        input.push_str(&framed(&did_save_message(&uri)));
        input.push_str(&framed(&request(3, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let completion = response_for(&messages, 2).expect("alias completion");
        let text = completion.to_string();
        assert!(text.contains("\"label\":\"Player\""), "{text}");
        assert!(text.contains("\"label\":\"playerName\""), "{text}");
        assert!(!text.contains("secret"), "{text}");
        let diagnostics = diagnostics_for(&messages, &uri);
        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic
                    .get("message")
                    .and_then(Json::as_str)
                    .is_some_and(|message| message.contains("not visible"))
            }),
            "{diagnostics:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lsp_reports_cross_package_cycle_diagnostics() {
        let root = oop_lsp_fixture("cycle-lsp", Some("hybrid"));
        write_source(
            &root,
            "src/a.morrow",
            "package pkg.a\n\nimport pkg.b.*\npub fn a() -> Int = b()\n",
        );
        write_source(
            &root,
            "src/b.morrow",
            "package pkg.b\n\nimport pkg.a.*\npub fn b() -> Int = a()\n",
        );
        let uri = format!("file://{}/src/a.morrow", root.display());
        let source = "package pkg.a\n\nimport pkg.b.*\npub fn a() -> Int = b()\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, source)));
        input.push_str(&framed(&request(2, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let diagnostics = diagnostics_for(&messages, &uri);
        let text = diagnostics
            .iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("M-1"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lsp_serves_number_aliases_classes_and_struct_attributes() {
        let root = oop_lsp_fixture("language-lsp", None);
        write_source(&root, "src/main.morrow", "fn main() {}\n");
        let uri = format!("file://{}/src/main.morrow", root.display());
        let source = "alias Health = Int\n\n@cstruct(\"Vector2\")\nextern c type CVector = { x: Float, y: Float }\n\nclass Player(name: Text, health: Health = 10) {\n    pub fn alive() -> Bool { self.health > 0 }\n}\n\nfn calculate(a: Number, b: Number) -> Number {\n    return a + b\n}\n\nfn main() {\n    let p = Player(\"Ada\", 5)\n    let n: Number = calculate(1, 2.5)\n    print(\"{p.alive()} {n}\")\n}\n";
        let broken = "alias A = B\nalias B = A\nfn main() {}\n";
        let mut input = String::new();
        input.push_str(&framed(&request(
            1,
            "initialize",
            Json::object(vec![(
                "rootUri",
                Json::text(format!("file://{}", root.display())),
            )]),
        )));
        input.push_str(&framed(&did_open_message(&uri, source)));
        input.push_str(&framed(&request(
            2,
            "textDocument/documentSymbol",
            Json::object(vec![(
                "textDocument",
                Json::object(vec![("uri", Json::text(uri.clone()))]),
            )]),
        )));
        input.push_str(&framed(&did_change_message(&uri, broken)));
        input.push_str(&framed(&did_save_message(&uri)));
        input.push_str(&framed(&request(3, "shutdown", Json::Null)));
        let mut output = Vec::new();
        {
            let mut server = Server::new(std::io::Cursor::new(input.into_bytes()), &mut output);
            server.run().unwrap();
        }
        let messages = parse_output(&output);
        let symbols = response_for(&messages, 2)
            .expect("document symbols")
            .to_string();
        assert!(symbols.contains("Health"), "{symbols}");
        assert!(symbols.contains("Player"), "{symbols}");
        assert!(symbols.contains("CVector"), "{symbols}");
        assert!(symbols.contains("@cstruct"), "{symbols}");
        let diagnostics = diagnostics_for(&messages, &uri);
        let text = diagnostics
            .iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("T015"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
