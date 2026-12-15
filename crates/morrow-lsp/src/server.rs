//! The JSON-RPC message loop.

use std::collections::HashMap;
use std::io::{BufRead, Write};

use crate::features::{self, Document, TOKEN_MODIFIERS, TOKEN_TYPES};
use crate::json::{self, Json};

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
    shutdown: bool,
}

impl<R: BufRead, W: Write> Server<R, W> {
    pub fn new(reader: R, writer: W) -> Self {
        Server {
            reader,
            writer,
            documents: HashMap::new(),
            workspace_library: false,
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
                    if let Some(root) = message
                        .get("params")
                        .and_then(|params| params.get("rootUri"))
                        .and_then(Json::as_str)
                    {
                        self.workspace_library = uri_path(root)
                            .map(|path| project_is_library(std::path::Path::new(&path)))
                            .unwrap_or(false);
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
        let library = self.workspace_library || uri.ends_with("lib.morrow");
        let document = Document::new(uri.to_string(), text.to_string(), library);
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
        let library = self.workspace_library || uri.ends_with("lib.morrow");
        let document = Document::new(uri.clone(), text.to_string(), library);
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
    let mut decoded = String::new();
    let mut chars = path.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            let hex = format!(
                "{}{}",
                chars.next().unwrap_or_default(),
                chars.next().unwrap_or_default()
            );
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                decoded.push(byte as char);
                continue;
            }
        }
        decoded.push(ch);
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
}
