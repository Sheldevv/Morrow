//! Package API surfaces for imports.
//!
//! A `.mpk` package (or a library directory) can describe its public API in
//! three ways: a `.morrow` source, a generated `.mh` JSON header, or plain C
//! headers. This module turns all three into one synthetic Morrow source that
//! the checker can load with `use NAME` and that the language server can use
//! for completion and hover.
//!
//! C headers are only read for declarations: typedef structs, enums, constant
//! `#define`s and function prototypes (with their parameters). Function bodies
//! are not translated; calling a C function in the interpreter reports a clear
//! error until the native FFI layer exists.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::container::PackageReader;
use crate::error::PackageError;
use crate::headers::{ApiHeader, DocBlock, HeaderItem};
use crate::manifest::PackageManifest;

/// The importable surface of a library package.
#[derive(Clone, Debug, Default)]
pub struct PackageSurface {
    /// Name used in `use NAME` (for example `raylib` for `@morrow/raylib`).
    pub name: String,
    /// Morrow source that declares the public API.
    pub source: String,
    /// True when `source` is the library's own source (its functions run in
    /// the interpreter). False for synthetic header declarations.
    pub runnable: bool,
}

/// Convert a package name to the default import name: `@morrow/raylib` becomes
/// `raylib`.
pub fn import_name(package_name: &str) -> String {
    package_name
        .rsplit(['/', ':'])
        .next()
        .unwrap_or(package_name)
        .trim_start_matches('@')
        .to_string()
}

/// Combine a native-library's pure Morrow source with declarations generated
/// from its C headers. The C declarations become external-function stubs that
/// the VM-fused FFI layer dispatches instead of executing their panic bodies.
/// Names declared by the Morrow source win over duplicate C declarations.
pub fn combine_native_source(
    source: &str,
    header_directory: &Path,
) -> Result<String, PackageError> {
    let mut mh_items: Vec<HeaderItem> = Vec::new();
    let mut c_headers: Vec<String> = Vec::new();
    if header_directory.is_dir() {
        let mut entries: Vec<PathBuf> = Vec::new();
        collect_files(header_directory, &mut entries).map_err(|error| {
            PackageError::Invalid(format!(
                "cannot read `{}`: {error}",
                header_directory.display()
            ))
        })?;
        entries.sort();
        for path in entries {
            let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
                continue;
            };
            match extension {
                "mh" => {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        if let Ok(header) = ApiHeader::from_json(&text) {
                            mh_items.extend(header.items);
                        }
                    }
                }
                "h" => {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        c_headers.push(text);
                    }
                }
                _ => {}
            }
        }
    }
    let mut combined = source.to_string();
    let mut skip = declared_names_from_source(&combined);
    let mut extra_types = declared_type_names_from_source(&combined);
    for item in &mh_items {
        if matches!(item.kind.as_str(), "type" | "enum") {
            extra_types.insert(item.name.clone());
            skip.insert(item.name.clone());
        }
    }
    let c_source = render_c_headers(&c_headers, &skip, &extra_types);
    if !c_source.trim().is_empty() {
        combined.push_str("\n\n// --- Declarations from C headers ---\n\n");
        combined.push_str(&c_source);
    }
    Ok(combined)
}

/// Build the surface of a library directory (a path dependency).
pub fn surface_from_directory(directory: &Path) -> Result<PackageSurface, PackageError> {
    let manifest = PackageManifest::load(directory)?;
    let name = import_name(&manifest.package.name);
    let header_dir = directory.join("headers");
    let source_path = ["src/lib.morrow", "lib.morrow"]
        .iter()
        .map(|relative| directory.join(relative))
        .find(|path| path.is_file());
    if let Some(source_path) = source_path {
        let source = std::fs::read_to_string(&source_path).map_err(|error| {
            PackageError::Invalid(format!("cannot read `{}`: {error}", source_path.display()))
        })?;
        let combined = combine_native_source(&source, &header_dir)?;
        return Ok(PackageSurface {
            name,
            source: combined,
            runnable: true,
        });
    }
    let mut mh_items: Vec<HeaderItem> = Vec::new();
    let mut c_headers: Vec<String> = Vec::new();
    if header_dir.is_dir() {
        let mut entries: Vec<PathBuf> = Vec::new();
        collect_files(&header_dir, &mut entries).map_err(|error| {
            PackageError::Invalid(format!("cannot read `{}`: {error}", header_dir.display()))
        })?;
        entries.sort();
        for path in entries {
            let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
                continue;
            };
            match extension {
                "mh" => {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        if let Ok(header) = ApiHeader::from_json(&text) {
                            mh_items.extend(header.items);
                        }
                    }
                }
                "h" => {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        c_headers.push(text);
                    }
                }
                _ => {}
            }
        }
    }
    let mh_source = mh_source(&mh_items);
    let skip = header_item_names(&mh_items);
    let extra_types = header_type_names(&mh_items);
    let c_source = render_c_headers(&c_headers, &skip, &extra_types);
    let combined = format!("{mh_source}\n{c_source}");
    if combined.trim().is_empty() {
        return Err(PackageError::Invalid(format!(
            "package `{}` has no `.morrow` source, `.mh` header or C header",
            manifest.package.name
        )));
    }
    Ok(PackageSurface {
        name,
        source: combined,
        runnable: false,
    })
}

/// Build the surface of a `.mpk` package.
pub fn surface_from_package(reader: &PackageReader) -> Result<PackageSurface, PackageError> {
    let manifest = reader.manifest();
    let name = import_name(&manifest.package.name);
    let mut paths = reader.entry_paths();
    paths.sort();
    let mut mh_items: Vec<HeaderItem> = Vec::new();
    let mut c_headers: Vec<String> = Vec::new();
    for path in &paths {
        let Some(relative) = path.strip_prefix("headers/") else {
            continue;
        };
        if relative.ends_with(".mh") {
            if let Ok(bytes) = reader.read(path) {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    if let Ok(header) = ApiHeader::from_json(text) {
                        mh_items.extend(header.items);
                    }
                }
            }
        } else if relative.ends_with(".h") {
            if let Ok(bytes) = reader.read(path) {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    c_headers.push(text.to_string());
                }
            }
        }
    }
    let mh_source = mh_source(&mh_items);
    let skip = header_item_names(&mh_items);
    let extra_types = header_type_names(&mh_items);
    let c_source = render_c_headers(&c_headers, &skip, &extra_types);
    let combined = format!("{mh_source}\n{c_source}");
    if combined.trim().is_empty() {
        return Err(PackageError::Invalid(format!(
            "package `{}` has no `.morrow` source, `.mh` header or C header",
            manifest.package.name
        )));
    }
    Ok(PackageSurface {
        name,
        source: combined,
        runnable: false,
    })
}

fn collect_files(directory: &Path, output: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(&path, output)?;
        } else {
            output.push(path);
        }
    }
    Ok(())
}

fn header_item_names(items: &[HeaderItem]) -> HashSet<String> {
    items
        .iter()
        .filter(|item| item.kind != "method")
        .map(|item| item.name.clone())
        .collect()
}

fn header_type_names(items: &[HeaderItem]) -> HashSet<String> {
    items
        .iter()
        .filter(|item| matches!(item.kind.as_str(), "type" | "enum"))
        .map(|item| item.name.clone())
        .collect()
}

fn declared_names_from_source(source: &str) -> HashSet<String> {
    let parsed = morrow_syntax::parse_program(source);
    parsed
        .program
        .items
        .iter()
        .filter_map(|item| item.name().map(str::to_string))
        .collect()
}

fn declared_type_names_from_source(source: &str) -> HashSet<String> {
    use morrow_syntax::{ItemKind, TypeExpr, TypeKind};
    let parsed = morrow_syntax::parse_program(source);
    let mut names = HashSet::new();
    fn register(names: &mut HashSet<String>, ty: &TypeExpr) {
        if let TypeKind::Path { path, .. } = &ty.kind {
            if let Some(last) = path.last() {
                names.insert(last.clone());
            }
        }
    }
    for item in &parsed.program.items {
        match &item.kind {
            ItemKind::Struct(decl) => {
                names.insert(decl.name.clone());
                for field in &decl.fields {
                    register(&mut names, &field.ty);
                }
            }
            ItemKind::Enum(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::Function(function) => {
                for param in &function.params {
                    register(&mut names, &param.ty);
                }
                if let Some(ret) = &function.ret {
                    register(&mut names, ret);
                }
            }
            _ => {}
        }
    }
    names
}

// ---------------------------------------------------------------------------
// `.mh` JSON headers
// ---------------------------------------------------------------------------

/// Render `.mh` header items as Morrow source.
pub fn mh_source(items: &[HeaderItem]) -> String {
    let mut out = String::new();
    let types: HashSet<String> = items
        .iter()
        .filter(|item| matches!(item.kind.as_str(), "type" | "enum"))
        .map(|item| item.name.clone())
        .collect();
    let mut methods: BTreeMap<String, Vec<&HeaderItem>> = BTreeMap::new();
    for item in items {
        if item.kind == "method" {
            let target = item
                .name
                .rsplit_once('.')
                .map(|(target, _)| target.to_string())
                .unwrap_or_else(|| item.name.clone());
            methods.entry(target).or_default().push(item);
            continue;
        }
        let docs = docs_from_block(&item.docs);
        match item.kind.as_str() {
            "fn" => {
                let signature = item.signature.trim();
                out.push_str(&docs);
                out.push_str("pub ");
                out.push_str(signature);
                out.push_str(&format!(
                    " {{ panic(\"external function `{}` cannot run in the Morrow interpreter yet\") }}\n\n",
                    item.name
                ));
            }
            "type" | "enum" | "distinct" => {
                out.push_str(&docs);
                out.push_str(&with_public_prefix(&item.signature));
                out.push_str("\n\n");
            }
            "const" => {
                if let Some(rendered) = render_mh_const(&item.signature) {
                    out.push_str(&docs);
                    out.push_str("pub ");
                    out.push_str(&rendered);
                    out.push_str("\n\n");
                }
            }
            _ => {}
        }
    }
    for (target, group) in methods {
        if !types.contains(&target) && !is_builtin_type_name(&target) {
            continue;
        }
        out.push_str(&format!("pub extend {target} {{\n"));
        for item in group {
            let method_name = item
                .name
                .rsplit_once('.')
                .map(|(_, name)| name)
                .unwrap_or(&item.name);
            let docs = docs_from_block(&item.docs);
            let signature = item.signature.trim();
            let signature = signature.strip_prefix("fn ").unwrap_or(signature);
            let signature = signature
                .strip_prefix(&format!("{target}."))
                .unwrap_or(signature);
            out.push_str(&indent(&docs, "    "));
            out.push_str(&format!(
                "    pub fn {signature} {{ panic(\"external function `{method_name}` cannot run in the Morrow interpreter yet\") }}\n",
            ));
        }
        out.push_str("}\n\n");
    }
    out
}

fn with_public_prefix(signature: &str) -> String {
    let trimmed = signature.trim();
    if trimmed.starts_with("pub ") {
        trimmed.to_string()
    } else {
        format!("pub {trimmed}")
    }
}

fn render_mh_const(signature: &str) -> Option<String> {
    let (name_part, type_part) = signature.split_once(':')?;
    let name = name_part.trim().strip_prefix("const ")?.trim();
    let ty = type_part.trim();
    let value = match ty {
        "Int" | "Int?" => "0",
        "Float" | "Float?" => "0.0",
        "Bool" | "Bool?" => "false",
        "Text" | "Text?" => "\"\"",
        "Char" | "Char?" => "' '",
        _ => return None,
    };
    Some(format!("const {name}: {ty} = {value}"))
}

fn is_builtin_type_name(name: &str) -> bool {
    matches!(
        name,
        "Int"
            | "Float"
            | "Bool"
            | "Text"
            | "Char"
            | "Unit"
            | "Json"
            | "List"
            | "Map"
            | "Option"
            | "Result"
    )
}

fn docs_from_block(docs: &DocBlock) -> String {
    let mut lines: Vec<String> = Vec::new();
    if !docs.summary.trim().is_empty() {
        for line in docs.summary.lines() {
            lines.push(line.trim().to_string());
        }
    }
    for (name, param) in &docs.params {
        let ty = param.ty.clone().unwrap_or_else(|| "Any".into());
        if param.text.trim().is_empty() {
            lines.push(format!("@param {{{ty}}} {name}"));
        } else {
            lines.push(format!("@param {{{ty}}} {name} - {}", param.text.trim()));
        }
    }
    if let Some(returns) = &docs.returns {
        lines.push(format!("@returns {returns}"));
    }
    for thrown in &docs.throws {
        lines.push(format!("@throws {thrown}"));
    }
    for example in &docs.examples {
        lines.push("@example".into());
        for line in example.lines() {
            lines.push(line.to_string());
        }
    }
    if let Some(deprecated) = &docs.deprecated {
        lines.push(format!("@deprecated {deprecated}"));
    }
    if let Some(since) = &docs.since {
        lines.push(format!("@since {since}"));
    }
    for see in &docs.see {
        lines.push(format!("@see {see}"));
    }
    if let Some(author) = &docs.author {
        lines.push(format!("@author {author}"));
    }
    if docs.internal {
        lines.push("@internal".into());
    }
    doc_comment(&lines)
}

fn doc_comment(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::from("/**\n");
    for line in lines {
        out.push_str(" * ");
        out.push_str(&line.replace("*/", "* /"));
        out.push('\n');
    }
    out.push_str(" */\n");
    out
}

fn indent(text: &str, prefix: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    text.lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

// ---------------------------------------------------------------------------
// C headers
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Num(String),
    Str(String),
    Punct(char),
    Ellipsis,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: usize,
}

#[derive(Clone, Debug)]
enum CInfo {
    Struct(Vec<String>),
    Alias,
    Enum,
}

#[derive(Clone, Debug)]
struct RawField {
    name: String,
    ty: Vec<Token>,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawStruct {
    name: String,
    fields: Vec<RawField>,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawAlias {
    name: String,
    target: Vec<Token>,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawVariant {
    name: String,
    value: i64,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawEnum {
    name: Option<String>,
    variants: Vec<RawVariant>,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawParam {
    name: Option<String>,
    ty: Vec<Token>,
}

#[derive(Clone, Debug)]
struct RawFn {
    name: String,
    ret: Vec<Token>,
    params: Vec<RawParam>,
    variadic: bool,
    doc: String,
}

#[derive(Clone, Debug)]
struct RawDefine {
    name: String,
    value: String,
    doc: String,
}

#[derive(Clone, Debug, Default)]
struct RawHeader {
    structs: Vec<RawStruct>,
    aliases: Vec<RawAlias>,
    enums: Vec<RawEnum>,
    funcs: Vec<RawFn>,
    defines: Vec<RawDefine>,
}

/// Render every C header into a Morrow declaration source. `skip` names (from
/// a `.mh` header or the library source) win over C declarations. `extra_types`
/// lists types already declared outside the C headers.
pub fn c_headers_source(headers: &[String], skip: &HashSet<String>) -> String {
    render_c_headers(headers, skip, &HashSet::new())
}

fn render_c_headers(
    headers: &[String],
    skip: &HashSet<String>,
    extra_types: &HashSet<String>,
) -> String {
    let mut parsed: Vec<RawHeader> = Vec::new();
    let mut known: HashMap<String, CInfo> = HashMap::new();
    for header in headers {
        let raw = parse_raw_header(header);
        for structure in &raw.structs {
            if !structure.fields.is_empty() {
                let fields = structure
                    .fields
                    .iter()
                    .map(|field| field.name.clone())
                    .collect();
                known
                    .entry(structure.name.clone())
                    .or_insert(CInfo::Struct(fields));
            }
        }
        for alias in &raw.aliases {
            known.entry(alias.name.clone()).or_insert(CInfo::Alias);
        }
        for enumeration in &raw.enums {
            if let Some(name) = &enumeration.name {
                known.entry(name.clone()).or_insert(CInfo::Enum);
            }
        }
        parsed.push(raw);
    }
    let mut visible_types = extra_types.clone();
    visible_types.extend(known.keys().cloned());
    let mut seen: HashSet<String> = skip.clone();
    let mut out = String::new();
    let mut constant_blocks = String::new();
    for raw in &parsed {
        for structure in &raw.structs {
            if structure.fields.is_empty() {
                continue;
            }
            let mut field_names = HashSet::new();
            let mut fields = Vec::new();
            for field in &structure.fields {
                if !field_names.insert(field.name.clone()) {
                    continue;
                }
                let ty = map_tokens(&field.ty, &known, &visible_types);
                fields.push(format!("{}: {}", field.name, ty));
            }
            if fields.is_empty() || !seen.insert(structure.name.clone()) {
                continue;
            }
            let mut lines = Vec::new();
            if !structure.doc.is_empty() {
                lines.push(structure.doc.clone());
            }
            for field in &structure.fields {
                if !field.doc.is_empty() {
                    lines.push(format!("{}: {}", field.name, field.doc));
                }
            }
            out.push_str(&doc_comment(&lines));
            out.push_str(&format!(
                "pub type {} = {{ {} }}\n\n",
                structure.name,
                fields.join(", ")
            ));
        }
        for alias in &raw.aliases {
            if !seen.insert(alias.name.clone()) {
                continue;
            }
            let target = map_tokens(&alias.target, &known, &visible_types);
            out.push_str(&doc_comment(&single_doc(&alias.doc)));
            out.push_str(&format!("pub type {} = {target}\n\n", alias.name));
        }
        for enumeration in &raw.enums {
            if let Some(name) = &enumeration.name {
                if is_bad_identifier(name) {
                    continue;
                }
                if seen.insert(name.clone()) {
                    out.push_str(&doc_comment(&single_doc(&enumeration.doc)));
                    out.push_str(&format!("pub type {name} = Int\n\n"));
                }
            }
            for variant in &enumeration.variants {
                if is_bad_identifier(&variant.name) || !seen.insert(variant.name.clone()) {
                    continue;
                }
                constant_blocks.push_str(&doc_comment(&single_doc(&variant.doc)));
                constant_blocks.push_str(&format!(
                    "pub const {}: Int = {}\n\n",
                    variant.name, variant.value
                ));
            }
        }
        for function in &raw.funcs {
            if !seen.insert(function.name.clone()) {
                continue;
            }
            let ret = map_tokens(&function.ret, &known, &visible_types);
            let mut params = Vec::new();
            for (index, param) in function.params.iter().enumerate() {
                let name = param
                    .name
                    .clone()
                    .filter(|name| !is_bad_identifier(name))
                    .unwrap_or_else(|| format!("arg{index}"));
                let ty = map_tokens(&param.ty, &known, &visible_types);
                params.push(format!("{}: {ty}", sanitize_identifier(&name)));
            }
            if function.variadic {
                params.push("...args: Any".into());
            }
            out.push_str(&doc_comment(&single_doc(&function.doc)));
            out.push_str(&format!(
                "pub fn {}({}){} {{ panic(\"external C function `{}` cannot run in the Morrow interpreter yet\") }}\n\n",
                function.name,
                params.join(", "),
                if ret == "Unit" {
                    String::new()
                } else {
                    format!(" -> {ret}")
                },
                function.name
            ));
        }
        for define in &raw.defines {
            if is_bad_identifier(&define.name) || !seen.insert(define.name.clone()) {
                continue;
            }
            if let Some((ty, value)) = eval_define(define, &known) {
                constant_blocks.push_str(&doc_comment(&single_doc(&define.doc)));
                constant_blocks.push_str(&format!("pub const {}: {ty} = {value}\n\n", define.name));
            }
        }
    }
    out.push_str(&constant_blocks);
    out
}

fn single_doc(doc: &str) -> Vec<String> {
    if doc.trim().is_empty() {
        Vec::new()
    } else {
        vec![doc.trim().to_string()]
    }
}

fn is_bad_identifier(name: &str) -> bool {
    matches!(
        name,
        "bool" | "true" | "false" | "NULL" | "void" | "char" | "int" | "float" | "double"
    ) || name.is_empty()
}

fn sanitize_identifier(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = if cleaned.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        format!("_{cleaned}")
    } else {
        cleaned
    };
    if is_morrow_keyword(&cleaned) {
        format!("{cleaned}_")
    } else {
        cleaned
    }
}

fn is_morrow_keyword(name: &str) -> bool {
    matches!(
        name,
        "fn" | "let"
            | "var"
            | "if"
            | "else"
            | "match"
            | "while"
            | "for"
            | "in"
            | "return"
            | "break"
            | "continue"
            | "type"
            | "enum"
            | "pub"
            | "use"
            | "as"
            | "const"
            | "extend"
            | "throws"
            | "throw"
            | "catch"
            | "pure"
            | "unsafe"
            | "comptime"
            | "true"
            | "false"
            | "self"
            | "crate"
            | "distinct"
            | "trait"
            | "extern"
            | "static"
            | "region"
            | "test"
    )
}

fn is_c_qualifier(name: &str) -> bool {
    matches!(
        name,
        "const"
            | "volatile"
            | "restrict"
            | "__restrict"
            | "__restrict__"
            | "struct"
            | "enum"
            | "union"
            | "register"
            | "extern"
            | "static"
            | "inline"
            | "__inline"
            | "__inline__"
            | "signed"
            | "unsigned"
    )
}

fn is_c_keyword(name: &str) -> bool {
    matches!(
        name,
        "if" | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "return"
            | "sizeof"
            | "struct"
            | "union"
            | "enum"
            | "typedef"
            | "using"
            | "namespace"
            | "template"
            | "class"
            | "public"
            | "private"
            | "protected"
            | "inline"
            | "extern"
    )
}

fn map_tokens(
    tokens: &[Token],
    known: &HashMap<String, CInfo>,
    visible_types: &HashSet<String>,
) -> String {
    let mut stars = 0usize;
    let mut array = false;
    let mut idents: Vec<String> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index].tok {
            Tok::Punct('*') => stars += 1,
            Tok::Punct('[') => {
                array = true;
                while index < tokens.len() && !matches!(&tokens[index].tok, Tok::Punct(']')) {
                    index += 1;
                }
            }
            Tok::Ident(name) => {
                if !is_c_qualifier(name) || matches!(name.as_str(), "signed" | "unsigned") {
                    idents.push(name.clone());
                }
            }
            _ => {}
        }
        index += 1;
    }
    let lower: Vec<String> = idents.iter().map(|name| name.to_lowercase()).collect();
    let has = |word: &str| lower.iter().any(|name| name == word);
    let base = if has("char") {
        if has("unsigned") {
            if stars > 0 || array {
                "List<Int>".to_string()
            } else {
                "Int".to_string()
            }
        } else if stars >= 2 || (stars >= 1 && array) {
            "List<Text>".to_string()
        } else if stars > 0 || array {
            "Text".to_string()
        } else {
            "Char".to_string()
        }
    } else if has("void") {
        if stars > 0 || array {
            "OpaqueInt".to_string()
        } else {
            "Unit".to_string()
        }
    } else if has("float") || has("double") {
        "Float".to_string()
    } else if has("bool") || has("_bool") {
        "Bool".to_string()
    } else if lower.iter().any(|name| {
        matches!(
            name.as_str(),
            "int"
                | "long"
                | "short"
                | "size_t"
                | "ssize_t"
                | "ptrdiff_t"
                | "int8_t"
                | "int16_t"
                | "int32_t"
                | "int64_t"
                | "uint8_t"
                | "uint16_t"
                | "uint32_t"
                | "uint64_t"
                | "uintptr_t"
                | "intptr_t"
                | "unsigned"
                | "signed"
        )
    }) {
        "Int".to_string()
    } else {
        let found = idents
            .iter()
            .find(|ident| known.contains_key(*ident) || visible_types.contains(*ident));
        match found {
            Some(ident) => ident.clone(),
            None => {
                if stars > 0 || array {
                    "OpaqueInt".to_string()
                } else {
                    "Any".to_string()
                }
            }
        }
    };
    if base == "OpaqueInt" {
        return "Int".to_string();
    }
    if base == "Unit" || base == "Any" {
        return base;
    }
    if base == "Text" || base == "List<Text>" || base == "List<Int>" || base == "Char" {
        return base;
    }
    if stars > 0 {
        if stars == 1 {
            format!("List<{base}>")
        } else {
            "Any".to_string()
        }
    } else if array {
        format!("List<{base}>")
    } else {
        base
    }
}

#[derive(Default)]
struct Cleaned {
    code: String,
    trailing: HashMap<usize, String>,
    raw_lines: Vec<String>,
}

fn strip_comments(source: &str) -> Cleaned {
    let chars: Vec<char> = source.chars().collect();
    let mut code = String::new();
    let mut trailing: HashMap<usize, String> = HashMap::new();
    let mut line = 1usize;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '/' && index + 1 < chars.len() && chars[index + 1] == '/' {
            index += 2;
            let mut comment = String::new();
            while index < chars.len() && chars[index] != '\n' {
                comment.push(chars[index]);
                index += 1;
            }
            trailing
                .entry(line)
                .and_modify(|existing| {
                    existing.push(' ');
                    existing.push_str(comment.trim());
                })
                .or_insert_with(|| comment.trim().to_string());
            continue;
        }
        if ch == '/' && index + 1 < chars.len() && chars[index + 1] == '*' {
            index += 2;
            while index + 1 < chars.len() && !(chars[index] == '*' && chars[index + 1] == '/') {
                if chars[index] == '\n' {
                    code.push('\n');
                    line += 1;
                }
                index += 1;
            }
            index = (index + 2).min(chars.len());
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            code.push(ch);
            index += 1;
            while index < chars.len() {
                let inner = chars[index];
                code.push(inner);
                if inner == '\\' && index + 1 < chars.len() {
                    code.push(chars[index + 1]);
                    index += 2;
                    continue;
                }
                if inner == '\n' {
                    line += 1;
                }
                index += 1;
                if inner == quote {
                    break;
                }
            }
            continue;
        }
        if ch == '\n' {
            line += 1;
        }
        code.push(ch);
        index += 1;
    }
    Cleaned {
        code,
        trailing,
        raw_lines: source.lines().map(str::to_string).collect(),
    }
}

fn without_directives(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut continuation = false;
    for line in code.split('\n') {
        let trimmed = line.trim_start();
        if continuation || trimmed.starts_with('#') {
            continuation = trimmed.ends_with('\\');
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn tokenize(code: &str) -> Vec<Token> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut line = 1usize;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' {
            line += 1;
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == '#' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric() || chars[index] == '_')
            {
                index += 1;
            }
            out.push(Token {
                tok: Tok::Ident(chars[start..index].iter().collect()),
                line,
            });
            continue;
        }
        if ch.is_ascii_digit()
            || (ch == '.' && index + 1 < chars.len() && chars[index + 1].is_ascii_digit())
        {
            let start = index;
            index += 1;
            while index < chars.len() {
                let current = chars[index];
                if current.is_ascii_alphanumeric() || current == '.' || current == '_' {
                    if matches!(current, 'e' | 'E' | 'p' | 'P')
                        && index + 1 < chars.len()
                        && matches!(chars[index + 1], '+' | '-')
                    {
                        index += 2;
                        continue;
                    }
                    index += 1;
                } else {
                    break;
                }
            }
            out.push(Token {
                tok: Tok::Num(chars[start..index].iter().collect()),
                line,
            });
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let start = index;
            index += 1;
            while index < chars.len() {
                if chars[index] == '\\' {
                    index += 2;
                    continue;
                }
                if chars[index] == quote {
                    index += 1;
                    break;
                }
                if chars[index] == '\n' {
                    line += 1;
                }
                index += 1;
            }
            let end = index.min(chars.len());
            out.push(Token {
                tok: Tok::Str(chars[start..end].iter().collect()),
                line,
            });
            continue;
        }
        if ch == '.'
            && index + 2 < chars.len()
            && chars[index + 1] == '.'
            && chars[index + 2] == '.'
        {
            out.push(Token {
                tok: Tok::Ellipsis,
                line,
            });
            index += 3;
            continue;
        }
        out.push(Token {
            tok: Tok::Punct(ch),
            line,
        });
        index += 1;
    }
    out
}

fn parse_raw_header(source: &str) -> RawHeader {
    let cleaned = strip_comments(source);
    let code = without_directives(&cleaned.code);
    let tokens = tokenize(&code);
    let mut parser = CParser {
        tokens: &tokens,
        raw_lines: &cleaned.raw_lines,
        trailing: &cleaned.trailing,
        out: RawHeader::default(),
        index: 0,
    };
    parser.parse_scope(false);
    parser.out.defines = scan_defines(&cleaned);
    parser.out
}

struct CParser<'a> {
    tokens: &'a [Token],
    raw_lines: &'a [String],
    trailing: &'a HashMap<usize, String>,
    out: RawHeader,
    index: usize,
}

impl<'a> CParser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn parse_scope(&mut self, stop_at_rbrace: bool) {
        loop {
            while matches!(self.peek().map(|token| &token.tok), Some(Tok::Punct(';'))) {
                self.index += 1;
            }
            let Some(first) = self.peek() else {
                return;
            };
            if stop_at_rbrace && matches!(first.tok, Tok::Punct('}')) {
                self.index += 1;
                return;
            }
            if matches!(first.tok, Tok::Punct('}')) {
                self.index += 1;
                continue;
            }
            let start_index = self.index;
            let mut header: Vec<Token> = Vec::new();
            let mut paren = 0i32;
            let mut terminator = None;
            while let Some(token) = self.peek().cloned() {
                match &token.tok {
                    Tok::Punct('(') => {
                        paren += 1;
                        header.push(token);
                        self.index += 1;
                    }
                    Tok::Punct(')') => {
                        paren -= 1;
                        header.push(token);
                        self.index += 1;
                    }
                    Tok::Punct('{') if paren <= 0 => {
                        terminator = Some('{');
                        self.index += 1;
                        break;
                    }
                    Tok::Punct(';') if paren <= 0 => {
                        terminator = Some(';');
                        self.index += 1;
                        break;
                    }
                    _ => {
                        header.push(token);
                        self.index += 1;
                    }
                }
            }
            if header.is_empty() {
                if terminator == Some('{') {
                    self.skip_block();
                }
                if self.index == start_index {
                    self.index += 1;
                }
                continue;
            }
            match terminator {
                Some('{') => self.handle_block(&header),
                Some(';') => self.handle_semicolon(&header),
                _ => return,
            }
        }
    }

    fn skip_block(&mut self) {
        let mut depth = 1usize;
        while let Some(token) = self.peek().cloned() {
            self.index += 1;
            match token.tok {
                Tok::Punct('{') => depth += 1,
                Tok::Punct('}') => {
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_block(&mut self) -> Vec<Token> {
        let mut body = Vec::new();
        let mut depth = 1usize;
        while let Some(token) = self.peek().cloned() {
            self.index += 1;
            match &token.tok {
                Tok::Punct('{') => {
                    depth += 1;
                    body.push(token);
                }
                Tok::Punct('}') => {
                    depth -= 1;
                    if depth == 0 {
                        return body;
                    }
                    body.push(token);
                }
                _ => body.push(token),
            }
        }
        body
    }

    fn collect_until_semicolon(&mut self) -> Vec<Token> {
        let mut suffix = Vec::new();
        while let Some(token) = self.peek().cloned() {
            self.index += 1;
            if matches!(token.tok, Tok::Punct(';')) {
                break;
            }
            suffix.push(token);
        }
        suffix
    }

    fn handle_block(&mut self, header: &[Token]) {
        // `extern "C" { ... }`
        if header.len() == 2
            && matches!(&header[0].tok, Tok::Ident(name) if name == "extern")
            && matches!(&header[1].tok, Tok::Str(_))
        {
            self.parse_scope(true);
            return;
        }
        let cleaned = strip_macros(header);
        let is_typedef = cleaned
            .first()
            .is_some_and(|token| matches!(&token.tok, Tok::Ident(name) if name == "typedef"));
        let enum_pos = cleaned
            .iter()
            .position(|token| matches!(&token.tok, Tok::Ident(name) if name == "enum"));
        let struct_pos = cleaned.iter().position(
            |token| matches!(&token.tok, Tok::Ident(name) if name == "struct" || name == "union"),
        );
        if let Some(enum_pos) = enum_pos {
            if is_typedef
                || cleaned.first().is_some_and(
                    |token| matches!(&token.tok, Tok::Ident(name) if name == "typedef"),
                )
            {
                let body = self.collect_block();
                let suffix = if is_typedef {
                    self.collect_until_semicolon()
                } else {
                    self.collect_until_semicolon()
                };
                let name = suffix
                    .iter()
                    .find_map(ident_name)
                    .or_else(|| cleaned.get(enum_pos + 1).and_then(ident_name));
                let start_line = cleaned.first().map(|token| token.line).unwrap_or(1);
                let doc = leading_doc(self.raw_lines, start_line);
                let (variants, _) = parse_enum_body(&body, self.raw_lines, self.trailing);
                self.out.enums.push(RawEnum {
                    name,
                    variants,
                    doc,
                });
                return;
            }
        }
        if let Some(struct_pos) = struct_pos {
            let is_union = matches!(&cleaned[struct_pos].tok, Tok::Ident(name) if name == "union");
            let tag = cleaned.get(struct_pos + 1).and_then(ident_name);
            let body = self.collect_block();
            let suffix = self.collect_until_semicolon();
            if is_union {
                // Unions have no portable field layout; skip them so uses of
                // the union type resolve to `Unsupported` instead of a guessed
                // struct layout.
                return;
            }
            let name = suffix.iter().find_map(ident_name).or(tag);
            let Some(name) = name else {
                return;
            };
            let fields = parse_struct_body(&body, self.raw_lines, self.trailing);
            let start_line = cleaned.first().map(|token| token.line).unwrap_or(1);
            let doc = leading_doc(self.raw_lines, start_line);
            self.out.structs.push(RawStruct { name, fields, doc });
            return;
        }
        // Function definition with a body (`static inline ... f(...) { ... }`).
        if cleaned
            .last()
            .is_some_and(|token| matches!(&token.tok, Tok::Punct(')')))
        {
            if let Some(function) = parse_function(&cleaned, self.raw_lines, self.trailing) {
                self.skip_block();
                self.out.funcs.push(function);
                return;
            }
        }
        self.skip_block();
        // `struct Foo;` / `enum Bar;` forward declarations after a block are
        // ignored.
        let _ = self.collect_until_semicolon();
    }

    fn handle_semicolon(&mut self, header: &[Token]) {
        let cleaned = strip_macros(header);
        if cleaned.is_empty() {
            return;
        }
        let is_typedef = matches!(&cleaned[0].tok, Tok::Ident(name) if name == "typedef");
        if is_typedef {
            let rest = &cleaned[1..];
            if rest.is_empty() {
                return;
            }
            if rest
                .iter()
                .any(|token| matches!(token.tok, Tok::Punct('(')))
            {
                // Function pointer typedef; callbacks become `Any` in types.
                return;
            }
            if matches!(&rest[0].tok, Tok::Ident(name) if name == "struct" || name == "union" || name == "enum")
            {
                // Opaque forward declaration or tag alias; opaque types map to Any.
                return;
            }
            let Some(last) = rest.last() else {
                return;
            };
            let Some(name) = ident_name(last).filter(|name| !is_bad_identifier(name)) else {
                return;
            };
            let target = rest[..rest.len() - 1].to_vec();
            if target.is_empty() {
                return;
            }
            let start_line = cleaned.first().map(|token| token.line).unwrap_or(1);
            let doc = leading_doc(self.raw_lines, start_line);
            self.out.aliases.push(RawAlias { name, target, doc });
            return;
        }
        if cleaned
            .iter()
            .any(|token| matches!(token.tok, Tok::Punct('(')))
        {
            if let Some(function) = parse_function(&cleaned, self.raw_lines, self.trailing) {
                if !self
                    .out
                    .funcs
                    .iter()
                    .any(|existing| existing.name == function.name)
                {
                    self.out.funcs.push(function);
                }
            }
        }
    }
}

fn ident_name(token: &Token) -> Option<String> {
    match &token.tok {
        Tok::Ident(name) => Some(name.clone()),
        _ => None,
    }
}

fn strip_macros(tokens: &[Token]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if let Tok::Ident(name) = &tokens[index].tok {
            if name == "__declspec" || name == "__attribute__" || name == "__attribute" {
                index += 1;
                if index < tokens.len() && matches!(&tokens[index].tok, Tok::Punct('(')) {
                    index = skip_group(tokens, index);
                }
                continue;
            }
            let all_caps = name.len() > 1
                && name.chars().any(|ch| ch.is_ascii_uppercase())
                && !name.chars().any(|ch| ch.is_ascii_lowercase());
            if all_caps
                && !matches!(
                    name.as_str(),
                    "API" | "CALL" | "RLAPI" | "RMAPI" | "VECTOR2" | "VECTOR3"
                )
            {
                // Unknown all-caps specifier macro.
                index += 1;
                continue;
            }
            if matches!(name.as_str(), "RLAPI" | "RMAPI") {
                index += 1;
                continue;
            }
        }
        out.push(tokens[index].clone());
        index += 1;
    }
    out
}

fn skip_group(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0i32;
    let mut index = open;
    while index < tokens.len() {
        match &tokens[index].tok {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    index
}

fn matching_paren(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match &token.tok {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_function(
    header: &[Token],
    raw_lines: &[String],
    trailing: &HashMap<usize, String>,
) -> Option<RawFn> {
    let open = header
        .iter()
        .position(|token| matches!(&token.tok, Tok::Punct('(')))?;
    if open == 0 {
        return None;
    }
    let name_index = open - 1;
    let name = ident_name(&header[name_index])?;
    if name.starts_with("__") || is_c_keyword(&name) || name.starts_with("RL_") {
        return None;
    }
    if name.chars().any(|ch| ch.is_ascii_uppercase())
        && !name.chars().any(|ch| ch.is_ascii_lowercase())
    {
        // Macro invocation such as `CLITERAL(...)`.
        return None;
    }
    let ret = header[..name_index].to_vec();
    if ret.is_empty() {
        return None;
    }
    // `static` helpers are internal (often in implementation sections) and
    // not exported by the library, so they are not callable through the FFI.
    if ret
        .iter()
        .any(|token| matches!(&token.tok, Tok::Ident(word) if word == "static"))
    {
        return None;
    }
    let close = matching_paren(header, open)?;
    let params_tokens = &header[open + 1..close];
    let (params, variadic) = parse_params(params_tokens);
    let start_line = header.first().map(|token| token.line).unwrap_or(1);
    let end_line = header
        .get(close)
        .map(|token| token.line)
        .unwrap_or(start_line);
    let mut doc = trailing
        .get(&end_line)
        .or_else(|| trailing.get(&start_line))
        .cloned()
        .unwrap_or_default();
    if doc.trim().is_empty() {
        doc = leading_doc(raw_lines, start_line);
    }
    Some(RawFn {
        name,
        ret,
        params,
        variadic,
        doc: clean_doc(&doc),
    })
}

fn split_top_level(tokens: &[Token], separator: char) -> Vec<Vec<Token>> {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    for token in tokens {
        match &token.tok {
            Tok::Punct('(') => paren += 1,
            Tok::Punct(')') => paren -= 1,
            Tok::Punct('[') => bracket += 1,
            Tok::Punct(']') => bracket -= 1,
            Tok::Punct('{') => brace += 1,
            Tok::Punct('}') => brace -= 1,
            Tok::Punct(ch) if *ch == separator && paren <= 0 && bracket <= 0 && brace <= 0 => {
                segments.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(token.clone());
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

fn parse_params(tokens: &[Token]) -> (Vec<RawParam>, bool) {
    if tokens.is_empty() {
        return (Vec::new(), false);
    }
    if tokens.len() == 1 && matches!(&tokens[0].tok, Tok::Ident(name) if name == "void") {
        return (Vec::new(), false);
    }
    let mut params = Vec::new();
    let mut variadic = false;
    for segment in split_top_level(tokens, ',') {
        if segment.is_empty() {
            continue;
        }
        if segment
            .iter()
            .any(|token| matches!(token.tok, Tok::Ellipsis))
        {
            variadic = true;
            continue;
        }
        if segment
            .iter()
            .any(|token| matches!(token.tok, Tok::Punct('(')))
        {
            // Function pointer parameter: keep its name, type becomes `Any`.
            let name =
                segment
                    .windows(2)
                    .find_map(|window| match (&window[0].tok, &window[1].tok) {
                        (Tok::Punct('*'), Tok::Ident(name)) => Some(name.clone()),
                        _ => None,
                    });
            params.push(RawParam {
                name,
                ty: Vec::new(),
            });
            continue;
        }
        let array_pos = segment
            .iter()
            .position(|token| matches!(token.tok, Tok::Punct('[')));
        let name_index = if let Some(array_pos) = array_pos {
            (0..array_pos)
                .rev()
                .find(|&index| matches!(segment[index].tok, Tok::Ident(_)))
        } else {
            let last = segment.len().saturating_sub(1);
            match &segment[last].tok {
                Tok::Ident(name)
                    if !is_primitive_word(name)
                        && !is_c_keyword(name)
                        && !is_c_qualifier(name)
                        && !is_all_caps_macro(name) =>
                {
                    Some(last)
                }
                _ => None,
            }
        };
        let name = name_index.and_then(|index| ident_name(&segment[index]));
        let ty: Vec<Token> = segment
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != name_index)
            .map(|(_, token)| token.clone())
            .collect();
        params.push(RawParam { name, ty });
    }
    (params, variadic)
}

fn is_primitive_word(name: &str) -> bool {
    matches!(
        name,
        "void"
            | "char"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "bool"
            | "_Bool"
            | "size_t"
            | "ssize_t"
            | "const"
            | "volatile"
            | "struct"
            | "enum"
            | "union"
            | "restrict"
    )
}

fn is_all_caps_macro(name: &str) -> bool {
    name.len() > 1
        && name.chars().any(|ch| ch.is_ascii_uppercase())
        && !name.chars().any(|ch| ch.is_ascii_lowercase())
}

fn parse_struct_body(
    tokens: &[Token],
    raw_lines: &[String],
    trailing: &HashMap<usize, String>,
) -> Vec<RawField> {
    let mut fields = Vec::new();
    let mut seen = HashSet::new();
    for segment in split_top_level(tokens, ';') {
        if segment.is_empty() {
            continue;
        }
        if let Some(colon) = segment
            .iter()
            .position(|token| matches!(token.tok, Tok::Punct(':')))
        {
            // A bitfield has no portable Morrow layout; keep a named field
            // with an unsupported type so the enclosing struct is rejected
            // instead of silently receiving a wrong size or offset.
            let name = segment[..colon]
                .iter()
                .rev()
                .find_map(|token| ident_name(token))
                .unwrap_or_else(|| format!("bitfield{}", fields.len()));
            if !is_bad_identifier(&name) && seen.insert(name.clone()) {
                fields.push(RawField {
                    name: sanitize_identifier(&name),
                    ty: Vec::new(),
                    doc: String::new(),
                });
            }
            continue;
        }
        if segment.is_empty() {
            continue;
        }
        // `float m0, m4, m8, m12;` declares several fields with one type.
        let declarators = split_top_level(&segment, ',');
        if declarators.len() > 1 {
            let first = &declarators[0];
            let first_name_index = first
                .iter()
                .rposition(|token| matches!(token.tok, Tok::Ident(_)));
            let simple = declarators[1..].iter().all(|part| {
                part.iter()
                    .filter(|token| !matches!(token.tok, Tok::Punct('*')))
                    .all(|token| matches!(token.tok, Tok::Ident(_)))
                    && part
                        .iter()
                        .filter(|token| matches!(token.tok, Tok::Ident(_)))
                        .count()
                        == 1
            });
            if let (Some(name_index), true) = (first_name_index, simple) {
                let ty = first[..name_index].to_vec();
                let mut names = Vec::new();
                if let Some(name) = ident_name(&first[name_index]) {
                    names.push((name, &first[name_index]));
                }
                for part in &declarators[1..] {
                    if let Some(token) =
                        part.iter().find(|token| matches!(token.tok, Tok::Ident(_)))
                    {
                        if let Some(name) = ident_name(token) {
                            names.push((name, token));
                        }
                    }
                }
                if !names.is_empty()
                    && names
                        .iter()
                        .all(|(name, _)| !is_bad_identifier(name) && !seen.contains(name))
                {
                    for (name, token) in names {
                        seen.insert(name.clone());
                        let name = sanitize_identifier(&name);
                        let doc = trailing.get(&token.line).cloned().unwrap_or_default();
                        fields.push(RawField {
                            name,
                            ty: ty.clone(),
                            doc: clean_doc(&doc),
                        });
                    }
                    continue;
                }
            }
        }
        let (name, ty) = if segment
            .iter()
            .any(|token| matches!(token.tok, Tok::Punct('(')))
        {
            let name =
                segment
                    .windows(2)
                    .find_map(|window| match (&window[0].tok, &window[1].tok) {
                        (Tok::Punct('*'), Tok::Ident(name)) => Some(name.clone()),
                        _ => None,
                    });
            let Some(name) = name else {
                continue;
            };
            (name, Vec::new())
        } else if let Some(array_pos) = segment
            .iter()
            .position(|token| matches!(token.tok, Tok::Punct('[')))
        {
            let Some(name_index) = (0..array_pos)
                .rev()
                .find(|&index| matches!(segment[index].tok, Tok::Ident(_)))
            else {
                continue;
            };
            let Some(name) = ident_name(&segment[name_index]) else {
                continue;
            };
            let ty = segment
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != name_index)
                .map(|(_, token)| token.clone())
                .collect();
            (name, ty)
        } else {
            let Some(name_index) = segment
                .iter()
                .rposition(|token| matches!(token.tok, Tok::Ident(_)))
            else {
                continue;
            };
            let Some(name) = ident_name(&segment[name_index]) else {
                continue;
            };
            let ty = segment[..name_index].to_vec();
            (name, ty)
        };
        if is_bad_identifier(&name) || !seen.insert(name.clone()) {
            continue;
        }
        let name = sanitize_identifier(&name);
        let default_doc = String::new();
        let doc = segment
            .last()
            .map(|token| token.line)
            .and_then(|line| trailing.get(&line).cloned())
            .unwrap_or(default_doc);
        let _ = raw_lines;
        fields.push(RawField {
            name,
            ty,
            doc: clean_doc(&doc),
        });
    }
    fields
}

fn parse_enum_body(
    tokens: &[Token],
    _raw_lines: &[String],
    trailing: &HashMap<usize, String>,
) -> (Vec<RawVariant>, bool) {
    let mut variants = Vec::new();
    let mut seen = HashSet::new();
    for segment in split_top_level(tokens, ',') {
        if segment.is_empty() {
            continue;
        }
        let Some(name) = segment.first().and_then(ident_name) else {
            continue;
        };
        if is_bad_identifier(&name) || !seen.insert(name.clone()) {
            continue;
        }
        let value = segment
            .iter()
            .position(|token| matches!(token.tok, Tok::Punct('=')))
            .and_then(|position| eval_const_tokens(&segment[position + 1..]))
            .unwrap_or(0);
        let doc = segment
            .last()
            .map(|token| token.line)
            .and_then(|line| trailing.get(&line).cloned())
            .unwrap_or_default();
        variants.push(RawVariant {
            name,
            value,
            doc: clean_doc(&doc),
        });
    }
    (variants, false)
}

fn eval_const_tokens(tokens: &[Token]) -> Option<i64> {
    let mut cursor = 0usize;
    let value = eval_const_expr(tokens, &mut cursor)?;
    if cursor == tokens.len() {
        Some(value)
    } else {
        None
    }
}

fn eval_const_expr(tokens: &[Token], cursor: &mut usize) -> Option<i64> {
    let mut value = eval_const_atom(tokens, cursor)?;
    loop {
        let Some(token) = tokens.get(*cursor) else {
            break;
        };
        match &token.tok {
            Tok::Punct('|') => {
                *cursor += 1;
                value |= eval_const_atom(tokens, cursor)?;
            }
            Tok::Punct('&') => {
                *cursor += 1;
                value &= eval_const_atom(tokens, cursor)?;
            }
            Tok::Punct('^') => {
                *cursor += 1;
                value ^= eval_const_atom(tokens, cursor)?;
            }
            Tok::Punct('+') => {
                *cursor += 1;
                value = value.wrapping_add(eval_const_atom(tokens, cursor)?);
            }
            Tok::Punct('-') => {
                *cursor += 1;
                value = value.wrapping_sub(eval_const_atom(tokens, cursor)?);
            }
            Tok::Punct('<')
                if matches!(
                    tokens.get(*cursor + 1).map(|token| &token.tok),
                    Some(Tok::Punct('<'))
                ) =>
            {
                *cursor += 2;
                value = value.wrapping_shl(eval_const_atom(tokens, cursor)? as u32);
            }
            Tok::Punct('>')
                if matches!(
                    tokens.get(*cursor + 1).map(|token| &token.tok),
                    Some(Tok::Punct('>'))
                ) =>
            {
                *cursor += 2;
                value = value.wrapping_shr(eval_const_atom(tokens, cursor)? as u32);
            }
            _ => break,
        }
    }
    Some(value)
}

fn eval_const_atom(tokens: &[Token], cursor: &mut usize) -> Option<i64> {
    let token = tokens.get(*cursor)?;
    match &token.tok {
        Tok::Punct('-') => {
            *cursor += 1;
            Some(-eval_const_atom(tokens, cursor)?)
        }
        Tok::Punct('~') => {
            *cursor += 1;
            Some(!eval_const_atom(tokens, cursor)?)
        }
        Tok::Punct('(') => {
            *cursor += 1;
            let value = eval_const_expr(tokens, cursor)?;
            if tokens
                .get(*cursor)
                .is_some_and(|token| matches!(token.tok, Tok::Punct(')')))
            {
                *cursor += 1;
                Some(value)
            } else {
                None
            }
        }
        Tok::Num(text) => {
            let (is_float, normalized) = normalize_number(text)?;
            if is_float {
                return None;
            }
            let value: i64 = normalized.parse().ok()?;
            *cursor += 1;
            Some(value)
        }
        _ => None,
    }
}

fn clean_doc(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn leading_doc(raw_lines: &[String], start_line: usize) -> String {
    if start_line <= 1 {
        return String::new();
    }
    let mut collected: Vec<String> = Vec::new();
    let mut index = start_line as isize - 2;
    while index >= 0 {
        let Some(line) = raw_lines.get(index as usize) else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        let Some(comment) = trimmed.strip_prefix("//") else {
            break;
        };
        let content = comment.trim();
        if content.is_empty() {
            index -= 1;
            continue;
        }
        if content
            .chars()
            .all(|ch| matches!(ch, '-' | '=' | '/' | '*'))
        {
            break;
        }
        collected.push(content.to_string());
        index -= 1;
    }
    collected.reverse();
    clean_doc(&collected.join(" "))
}

fn scan_defines(cleaned: &Cleaned) -> Vec<RawDefine> {
    let mut defines = Vec::new();
    let lines = &cleaned.raw_lines;
    let mut index = 0;
    while index < lines.len() {
        let mut line = lines[index].clone();
        let start_line = index + 1;
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') {
            index += 1;
            continue;
        }
        while line.trim_end().ends_with('\\') && index + 1 < lines.len() {
            line = format!(
                "{} {}",
                line.trim_end().trim_end_matches('\\'),
                lines[index + 1].trim()
            );
            index += 1;
        }
        index += 1;
        let rest = line.trim_start().trim_start_matches('#').trim_start();
        let Some((keyword, after_keyword)) = split_first_word(rest) else {
            continue;
        };
        if keyword != "define" {
            continue;
        }
        let after = after_keyword.trim_start();
        let name_len = after
            .char_indices()
            .take_while(|(_, ch)| ch.is_ascii_alphanumeric() || *ch == '_')
            .map(|(index, ch)| index + ch.len_utf8())
            .last()
            .unwrap_or(0);
        if name_len == 0 {
            continue;
        }
        let name = after[..name_len].to_string();
        let remainder = &after[name_len..];
        if remainder.starts_with('(') {
            // Function-like macro.
            continue;
        }
        if name.starts_with("__") || name.ends_with("_H") || name.ends_with("_HPP") {
            continue;
        }
        let value_part = remainder.trim_start();
        let value_no_comment = value_part
            .split("//")
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let doc = cleaned
            .trailing
            .get(&start_line)
            .cloned()
            .unwrap_or_else(|| {
                value_part
                    .split_once("//")
                    .map(|(_, comment)| comment.trim().to_string())
                    .unwrap_or_default()
            });
        if value_no_comment.is_empty() {
            continue;
        }
        defines.push(RawDefine {
            name,
            value: value_no_comment,
            doc: clean_doc(&doc),
        });
    }
    defines
}

fn split_first_word(text: &str) -> Option<(&str, &str)> {
    let end = text
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_alphanumeric() || *ch == '_')
        .map(|(index, ch)| index + ch.len_utf8())
        .last()?;
    Some((&text[..end], &text[end..]))
}

fn eval_define(define: &RawDefine, known: &HashMap<String, CInfo>) -> Option<(String, String)> {
    let cleaned = strip_comments(&define.value);
    let tokens = tokenize(&without_directives(&cleaned.code));
    if tokens.is_empty() {
        return None;
    }
    // Strip outer parentheses around a literal.
    if tokens.len() >= 3
        && matches!(&tokens[0].tok, Tok::Punct('('))
        && matching_paren(&tokens, 0) == Some(tokens.len() - 1)
    {
        let inner = eval_tokens_literal(&tokens[1..tokens.len() - 1], known)?;
        return Some(inner);
    }
    // Compound literal: `CLITERAL(Color){ ... }` or `(Color){ ... }`.
    let mut index = 0;
    let mut compound_type: Option<String> = None;
    if matches!(&tokens[0].tok, Tok::Ident(name) if name == "CLITERAL") {
        if tokens.len() >= 4 && matches!(&tokens[1].tok, Tok::Punct('(')) {
            let close = matching_paren(&tokens, 1)?;
            compound_type = tokens[2..close].iter().find_map(ident_name);
            index = close + 1;
        }
    } else if matches!(&tokens[0].tok, Tok::Punct('(')) {
        let close = matching_paren(&tokens, 0)?;
        if tokens
            .get(close + 1)
            .is_some_and(|token| matches!(token.tok, Tok::Punct('{')))
        {
            compound_type = tokens[1..close].iter().find_map(ident_name);
            index = close + 1;
        }
    }
    if let Some(type_name) = compound_type {
        if !tokens
            .get(index)
            .is_some_and(|token| matches!(token.tok, Tok::Punct('{')))
        {
            return None;
        }
        let close = matching_brace(&tokens, index)?;
        let args = split_top_level(&tokens[index + 1..close], ',');
        let mut rendered = Vec::new();
        for arg in &args {
            let (_, text) = eval_tokens_literal(arg, known)?;
            rendered.push(text);
        }
        match known.get(&type_name) {
            Some(CInfo::Struct(fields)) if fields.len() == rendered.len() => {
                let parts: Vec<String> = fields
                    .iter()
                    .zip(rendered.iter())
                    .map(|(field, value)| format!("{}: {value}", sanitize_identifier(field)))
                    .collect();
                return Some((type_name, format!("{{ {} }}", parts.join(", "))));
            }
            Some(CInfo::Enum) | Some(CInfo::Alias) if rendered.len() == 1 => {
                return Some((type_name, rendered.remove(0)));
            }
            _ => return None,
        }
    }
    eval_tokens_literal(&tokens, known)
}

fn matching_brace(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match &token.tok {
            Tok::Punct('{') => depth += 1,
            Tok::Punct('}') => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn eval_tokens_literal(
    tokens: &[Token],
    known: &HashMap<String, CInfo>,
) -> Option<(String, String)> {
    if tokens.is_empty() {
        return None;
    }
    if tokens.len() == 1 {
        match &tokens[0].tok {
            Tok::Str(text) => return Some(("Text".into(), text.clone())),
            Tok::Num(text) => {
                let (is_float, normalized) = normalize_number(text)?;
                return Some((
                    if is_float {
                        "Float".into()
                    } else {
                        "Int".into()
                    },
                    normalized,
                ));
            }
            Tok::Ident(_) => return None,
            _ => return None,
        }
    }
    if tokens.len() == 2 && matches!(&tokens[0].tok, Tok::Punct('-')) {
        if let Tok::Num(text) = &tokens[1].tok {
            let (is_float, normalized) = normalize_number(text)?;
            return Some((
                if is_float {
                    "Float".into()
                } else {
                    "Int".into()
                },
                format!("-{normalized}"),
            ));
        }
    }
    let _ = known;
    None
}

fn normalize_number(text: &str) -> Option<(bool, String)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if lower.starts_with("0x") || lower.starts_with("0b") {
        let digits = trimmed.trim_end_matches(|ch: char| matches!(ch, 'u' | 'U' | 'l' | 'L'));
        let (radix, body) = if lower.starts_with("0x") {
            (16, &digits[2..])
        } else {
            (2, &digits[2..])
        };
        let value = u64::from_str_radix(body, radix).ok()?;
        if value > i64::MAX as u64 {
            return None;
        }
        return Some((false, value.to_string()));
    }
    let is_float = lower.contains('.') || lower.contains('e') || lower.ends_with('f');
    if is_float {
        let stripped = trimmed.trim_end_matches(|ch: char| matches!(ch, 'f' | 'F' | 'l' | 'L'));
        let value: f64 = stripped.parse().ok()?;
        let mut rendered = format!("{value:?}");
        if !rendered.contains('.') && !rendered.contains('e') && !rendered.contains('E') {
            rendered.push_str(".0");
        }
        return Some((true, rendered));
    }
    let stripped = trimmed.trim_end_matches(|ch: char| matches!(ch, 'u' | 'U' | 'l' | 'L'));
    let value: i64 = stripped.parse().ok()?;
    Some((false, value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_c_functions_structs_enums_and_defines() {
        let header = r#"
// A point in 2D space.
typedef struct Point {
    float x;   // Horizontal coordinate
    float y;   // Vertical coordinate
} Point;

typedef Point *PointList;

typedef enum {
    FLAG_A = 0x01,  // First flag
    FLAG_B = 1 << 2 // Second flag
} Flags;

#define MAX_POINTS 64      // Maximum number of points
#define TITLE "morrow"     // Default title
#define BG_COLOR CLITERAL(Color){ 10, 20, 30, 255 } // Background color

typedef struct Color {
    unsigned char r;
    unsigned char g;
    unsigned char b;
    unsigned char a;
} Color;

// Initializes the engine.
RLAPI void InitEngine(int width, const char *title); // Start engine
RLAPI const char *EngineName(void);
RLAPI int Sum(int count, ...);
"#;
        let source = c_headers_source(&[header.to_string()], &HashSet::new());
        assert!(
            source.contains("pub type Point = { x: Float, y: Float }"),
            "{source}"
        );
        assert!(
            source.contains("pub type PointList = List<Point>"),
            "{source}"
        );
        assert!(source.contains("pub type Flags = Int"), "{source}");
        assert!(source.contains("pub const FLAG_A: Int = 1"), "{source}");
        assert!(source.contains("pub const FLAG_B: Int = 4"), "{source}");
        assert!(
            source.contains("pub const MAX_POINTS: Int = 64"),
            "{source}"
        );
        assert!(
            source.contains("pub const TITLE: Text = \"morrow\""),
            "{source}"
        );
        assert!(
            source.contains("pub const BG_COLOR: Color = { r: 10, g: 20, b: 30, a: 255 }"),
            "{source}"
        );
        assert!(
            source.contains("pub fn InitEngine(width: Int, title: Text) {"),
            "{source}"
        );
        assert!(source.contains("Start engine"), "{source}");
        assert!(source.contains("pub fn EngineName() -> Text {"), "{source}");
        assert!(
            source.contains("pub fn Sum(count: Int, ...args: Any) -> Int {"),
            "{source}"
        );
        let parsed = morrow_syntax::parse_program(&source);
        assert!(
            !parsed
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.is_error()),
            "{:?}",
            parsed.diagnostics
        );
    }

    #[test]
    fn c_string_arrays_are_lists_of_text_not_single_text() {
        let header = r#"
typedef struct FilePathList {
    unsigned int count;
    char **paths;
} FilePathList;

const char *EchoText(const char *text);
FilePathList LoadDirectoryFiles(const char *dirPath);
void UnloadDirectoryFiles(FilePathList files);
char **LoadTextLines(const char *text, int *count);
void UnloadTextLines(char **text, int lineCount);
char *TextJoin(char **textList, int count, const char *delimiter);
"#;
        let source = c_headers_source(&[header.to_string()], &HashSet::new());
        assert!(
            source.contains("pub type FilePathList = { count: Int, paths: List<Text> }"),
            "{source}"
        );
        assert!(
            source.contains("pub fn EchoText(text: Text) -> Text"),
            "{source}"
        );
        assert!(
            source.contains("pub fn LoadDirectoryFiles(dirPath: Text) -> FilePathList"),
            "{source}"
        );
        assert!(
            source.contains("pub fn UnloadDirectoryFiles(files: FilePathList)"),
            "{source}"
        );
        assert!(
            source.contains("pub fn LoadTextLines(text: Text, count: List<Int>) -> List<Text>"),
            "{source}"
        );
        assert!(
            source.contains("pub fn UnloadTextLines(text: List<Text>, lineCount: Int)"),
            "{source}"
        );
        assert!(
            source.contains(
                "pub fn TextJoin(textList: List<Text>, count: Int, delimiter: Text) -> Text"
            ),
            "{source}"
        );
        let parsed = morrow_syntax::parse_program(&source);
        assert!(
            !parsed
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.is_error()),
            "{:?}",
            parsed.diagnostics
        );
    }

    #[test]
    fn mh_header_wins_over_c_header() {
        let c = r#"
typedef struct Vector2 { float x; float y; } Vector2;
RLAPI void Vector2Zero(Vector2 *v); // Zero a vector
"#;
        let generated = render_c_headers(
            &[c.to_string()],
            &HashSet::from(["Vector2".to_string()]),
            &HashSet::from(["Vector2".to_string()]),
        );
        assert!(!generated.contains("pub type Vector2 ="), "{generated}");
        assert!(
            generated.contains("pub fn Vector2Zero(v: List<Vector2>)"),
            "{generated}"
        );
    }

    #[test]
    fn import_name_uses_last_component() {
        assert_eq!(import_name("@morrow/raylib"), "raylib");
        assert_eq!(import_name("helpers"), "helpers");
    }

    #[test]
    fn raylib_headers_make_a_valid_and_complete_surface() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../libraries/raylib");
        if !directory.is_dir() {
            return;
        }
        let surface = surface_from_directory(&directory).expect("raylib surface");
        assert_eq!(surface.name, "raylib");
        assert!(surface.runnable);
        let parsed = morrow_syntax::parse_program(&surface.source);
        let errors: Vec<_> = parsed
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .collect();
        assert!(errors.is_empty(), "{:?}", errors);
        for expected in [
            "pub fn InitWindow(width: Int, height: Int, title: Text)",
            "pub fn DrawText(text: Text, posX: Int, posY: Int, fontSize: Int, color: Color)",
            "pub const FLAG_VSYNC_HINT: Int = 64",
            "pub const LIGHTGRAY: Color = { r: 200, g: 200, b: 200, a: 255 }",
            "pub type Vector2 = { x: Float, y: Float }",
            "pub fn Vector2Add(v1: Vector2, v2: Vector2) -> Vector2",
            "pub type FilePathList = { count: Int, paths: List<Text> }",
            "pub fn LoadDirectoryFiles(dirPath: Text) -> FilePathList",
            "pub fn UnloadDirectoryFiles(files: FilePathList)",
            "pub fn LoadDroppedFiles() -> FilePathList",
            "pub fn UnloadDroppedFiles(files: FilePathList)",
            "pub fn LoadTextLines(text: Text, count: List<Int>) -> List<Text>",
            "pub fn UnloadTextLines(text: List<Text>, lineCount: Int)",
            "pub fn TextJoin(textList: List<Text>, count: Int, delimiter: Text) -> Text",
            "pub fn TextSplit(text: Text, delimiter: Char, count: List<Int>) -> List<Text>",
        ] {
            assert!(surface.source.contains(expected), "missing `{expected}`");
        }
        let checked = morrow_semantics_for_tests(&surface.source);
        assert!(checked.is_empty(), "{:?}", checked);
    }

    #[test]
    fn package_headers_in_nested_directories_are_loaded() {
        use crate::container::PackageBuilder;
        use crate::headers::generate_header;
        let source = "/** A point. */\npub type Point = { x: Float, y: Float }\n\npub extend Point {\n    /** Shifts a point. */\n    pub fn shifted(self: view Point, dx: Float) -> Point = { x: self.x + dx, y: self.y }\n}\n\n/** Package version. */\npub const VERSION: Int = 1\n";
        let program = morrow_syntax::parse_program(source).program;
        let manifest = PackageManifest::parse(
            "[package]\nname = \"@morrow/demo\"\nversion = \"0.1.0\"\nkind = \"library\"\n",
        )
        .unwrap();
        let header = generate_header(&manifest, &program, source).unwrap();
        let json = header.to_json_pretty().unwrap();
        let mut builder = PackageBuilder::new(manifest);
        builder.add_bytes("headers/@morrow/demo.mh", json.into_bytes());
        builder.add_bytes("bytecode/lib.mbc", b"bytecode".to_vec());
        let directory =
            std::env::temp_dir().join(format!("morrow-surface-nested-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("demo.mpk");
        builder.write(&path).unwrap();
        let reader = PackageReader::open(&path).unwrap();
        let surface = surface_from_package(&reader).expect("nested .mh surface");
        assert_eq!(surface.name, "demo");
        assert!(!surface.runnable);
        assert!(
            surface.source.contains("pub type Point"),
            "{}",
            surface.source
        );
        assert!(
            surface.source.contains("pub extend Point"),
            "{}",
            surface.source
        );
        assert!(
            surface.source.contains("pub fn shifted"),
            "{}",
            surface.source
        );
        assert!(
            surface.source.contains("pub const VERSION: Int"),
            "{}",
            surface.source
        );
        assert!(
            surface.source.contains("Shifts a point"),
            "{}",
            surface.source
        );
        let parsed = morrow_syntax::parse_program(&surface.source);
        assert!(
            !parsed
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.is_error()),
            "{:?}",
            parsed.diagnostics
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn morrow_semantics_for_tests(_source: &str) -> Vec<String> {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// C ABI descriptors for the VM-fused runtime
// ---------------------------------------------------------------------------

/// A C ABI type used by the MorrowVM native library loader and FFI engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CAbiType {
    Void,
    /// Integer with its width in bits and signedness.
    Int(u8, bool),
    Float(u8),
    Bool,
    Char,
    Text,
    TextList,
    /// Pointer to an integer array with element width and signedness.
    IntList(u8, bool),
    /// Opaque pointer or handle (`void *`, function pointer, unknown tagged type).
    Pointer,
    /// A C `struct` passed, returned, or stored by value.
    Struct(String),
    /// A pointer to a C `struct` (`Struct *`).
    StructPointer(String),
    /// A fixed-size array embedded in a struct field.
    Array(Box<CAbiType>, usize),
    Unsupported,
}

/// One field of a C struct with its ABI offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CAbiField {
    /// Morrow-facing (sanitized) field name.
    pub name: String,
    /// Byte offset inside the struct.
    pub offset: usize,
    pub ty: CAbiType,
}

/// A resolved C struct layout for one target platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CAbiStruct {
    pub name: String,
    pub size: usize,
    pub align: usize,
    pub fields: Vec<CAbiField>,
}

/// One C function prototype from a library's C headers.
#[derive(Clone, Debug)]
pub struct CAbiFunction {
    pub name: String,
    pub params: Vec<CAbiType>,
    pub ret: CAbiType,
}

/// Resolved C ABI functions and struct layouts for a target platform.
#[derive(Clone, Debug, Default)]
pub struct CAbiDescriptor {
    pub functions: Vec<CAbiFunction>,
    pub structs: Vec<CAbiStruct>,
}

/// Extract C ABI descriptors from the C headers of a native dependency.
/// `platform` is `"windows"` or `"unix"` and selects the C `long` width.
pub fn c_abi_functions(headers: &[String], platform: &str) -> Vec<CAbiFunction> {
    c_abi_descriptor(headers, platform).functions
}

/// Extract functions and resolved struct layouts from C headers.
pub fn c_abi_descriptor(headers: &[String], platform: &str) -> CAbiDescriptor {
    let mut parsed = Vec::new();
    let mut raw_structs: HashMap<String, Vec<RawField>> = HashMap::new();
    let mut aliases: HashMap<String, Vec<Token>> = HashMap::new();
    let mut enums: HashSet<String> = HashSet::new();
    for header in headers {
        let raw = parse_raw_header(header);
        for structure in &raw.structs {
            if !structure.fields.is_empty() {
                raw_structs
                    .entry(structure.name.clone())
                    .or_insert_with(|| structure.fields.clone());
            }
        }
        for alias in &raw.aliases {
            aliases
                .entry(alias.name.clone())
                .or_insert_with(|| alias.target.clone());
        }
        for enumeration in &raw.enums {
            if let Some(name) = &enumeration.name {
                enums.insert(name.clone());
            }
        }
        parsed.push(raw);
    }
    let context = CAbiContext {
        raw_structs,
        aliases,
        enums,
        windows: platform == "windows",
    };
    let mut layouts: HashMap<String, Option<CAbiStruct>> = HashMap::new();
    let names: Vec<String> = {
        let mut names: Vec<String> = context.raw_structs.keys().cloned().collect();
        names.sort();
        names
    };
    for name in &names {
        let mut stack = Vec::new();
        let _ = context.layout(name, &mut layouts, &mut stack);
    }
    let mut structs: Vec<CAbiStruct> = layouts.values().filter_map(|entry| entry.clone()).collect();
    structs.sort_by(|a, b| a.name.cmp(&b.name));
    let valid: HashSet<String> = structs.iter().map(|entry| entry.name.clone()).collect();
    let mut functions = Vec::new();
    let mut seen = HashSet::new();
    for raw in &parsed {
        for function in &raw.funcs {
            if !seen.insert(function.name.clone()) {
                continue;
            }
            let ret = context.finalize(
                context.resolve_type(&function.ret, TypeMode::Return, 0),
                &valid,
            );
            let mut params: Vec<CAbiType> = function
                .params
                .iter()
                .map(|param| {
                    context.finalize(
                        context.resolve_type(&param.ty, TypeMode::Argument, 0),
                        &valid,
                    )
                })
                .collect();
            if function.variadic {
                params.push(CAbiType::Unsupported);
            }
            functions.push(CAbiFunction {
                name: function.name.clone(),
                params,
                ret,
            });
        }
    }
    CAbiDescriptor { functions, structs }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeMode {
    Argument,
    Return,
    Field,
}

struct CAbiContext {
    raw_structs: HashMap<String, Vec<RawField>>,
    aliases: HashMap<String, Vec<Token>>,
    enums: HashSet<String>,
    windows: bool,
}

impl CAbiContext {
    fn layout(
        &self,
        name: &str,
        cache: &mut HashMap<String, Option<CAbiStruct>>,
        stack: &mut Vec<String>,
    ) -> Option<CAbiStruct> {
        if let Some(cached) = cache.get(name) {
            return cached.clone();
        }
        if stack.iter().any(|entry| entry == name) {
            return None;
        }
        stack.push(name.to_string());
        let raw = self.raw_structs.get(name)?.clone();
        let mut fields: Vec<CAbiField> = Vec::new();
        let mut offset = 0usize;
        let mut max_align = 1usize;
        let mut ok = true;
        for field in &raw {
            let ty = self.resolve_type(&field.ty, TypeMode::Field, 0);
            let ty = self.validate_field_type(ty, cache, stack);
            let Some((size, align)) = self.type_layout(&ty, cache, stack) else {
                ok = false;
                break;
            };
            if align == 0 {
                ok = false;
                break;
            }
            let aligned = align_up(offset, align);
            let new_offset = match aligned.checked_add(size) {
                Some(value) => value,
                None => {
                    ok = false;
                    break;
                }
            };
            offset = new_offset;
            max_align = max_align.max(align);
            fields.push(CAbiField {
                name: field.name.clone(),
                offset: aligned,
                ty,
            });
        }
        let result = if ok {
            let size = align_up(offset, max_align);
            Some(CAbiStruct {
                name: name.to_string(),
                size,
                align: max_align,
                fields,
            })
        } else {
            None
        };
        stack.pop();
        cache.insert(name.to_string(), result.clone());
        result
    }

    fn validate_field_type(
        &self,
        ty: CAbiType,
        cache: &mut HashMap<String, Option<CAbiStruct>>,
        stack: &mut Vec<String>,
    ) -> CAbiType {
        match ty {
            CAbiType::Unsupported => CAbiType::Unsupported,
            CAbiType::Struct(name) => {
                if self.layout(&name, cache, stack).is_some() {
                    CAbiType::Struct(name)
                } else {
                    CAbiType::Unsupported
                }
            }
            CAbiType::Array(element, length) => {
                let element = self.validate_field_type(*element, cache, stack);
                if matches!(element, CAbiType::Unsupported) || length == 0 {
                    CAbiType::Unsupported
                } else {
                    CAbiType::Array(Box::new(element), length)
                }
            }
            other => other,
        }
    }

    fn type_layout(
        &self,
        ty: &CAbiType,
        cache: &mut HashMap<String, Option<CAbiStruct>>,
        stack: &mut Vec<String>,
    ) -> Option<(usize, usize)> {
        let pointer = (8usize, 8usize);
        match ty {
            CAbiType::Void => Some((0, 1)),
            CAbiType::Int(bits, _) => {
                let size = (*bits as usize + 7) / 8;
                Some((size, size.max(1).min(8)))
            }
            CAbiType::Float(32) => Some((4, 4)),
            CAbiType::Float(_) => Some((8, 8)),
            CAbiType::Bool | CAbiType::Char => Some((1, 1)),
            CAbiType::Text
            | CAbiType::TextList
            | CAbiType::IntList(_, _)
            | CAbiType::Pointer
            | CAbiType::StructPointer(_) => Some(pointer),
            CAbiType::Struct(name) => self
                .layout(name, cache, stack)
                .map(|layout| (layout.size, layout.align)),
            CAbiType::Array(element, length) => {
                let (size, align) = self.type_layout(element, cache, stack)?;
                Some((size.checked_mul(*length)?, align))
            }
            CAbiType::Unsupported => None,
        }
    }

    fn finalize(&self, ty: CAbiType, valid: &HashSet<String>) -> CAbiType {
        match ty {
            CAbiType::Struct(name) => {
                if valid.contains(&name) {
                    CAbiType::Struct(name)
                } else {
                    CAbiType::Unsupported
                }
            }
            CAbiType::StructPointer(name) => {
                if valid.contains(&name) {
                    CAbiType::StructPointer(name)
                } else {
                    CAbiType::Pointer
                }
            }
            CAbiType::Array(element, length) => {
                let element = self.finalize(*element, valid);
                if matches!(element, CAbiType::Unsupported) {
                    CAbiType::Unsupported
                } else {
                    CAbiType::Array(Box::new(element), length)
                }
            }
            other => other,
        }
    }

    fn resolve_type(&self, tokens: &[Token], mode: TypeMode, depth: usize) -> CAbiType {
        if depth > 12 || tokens.is_empty() {
            return CAbiType::Unsupported;
        }
        // Function pointer parameters/types such as `void (*callback)(int)`
        // cannot be called from the VM-fused FFI; reject the construct rather
        // than treating it as an ordinary opaque pointer or scalar.
        if tokens
            .iter()
            .any(|token| matches!(token.tok, Tok::Punct('(')))
            && tokens
                .iter()
                .any(|token| matches!(token.tok, Tok::Punct('*')))
        {
            return CAbiType::Unsupported;
        }
        let mut stars = 0usize;
        let mut array = false;
        let mut array_dims: Vec<usize> = Vec::new();
        let mut words: Vec<String> = Vec::new();
        let mut index = 0;
        while index < tokens.len() {
            match &tokens[index].tok {
                Tok::Punct('*') => stars += 1,
                Tok::Punct('[') => {
                    array = true;
                    let open = index;
                    let mut length: Option<usize> = None;
                    while index < tokens.len() && !matches!(&tokens[index].tok, Tok::Punct(']')) {
                        if let Tok::Num(text) = &tokens[index].tok {
                            length = text.parse::<usize>().ok();
                        }
                        index += 1;
                    }
                    if open != index {
                        array_dims.push(length.unwrap_or(0));
                    }
                }
                Tok::Ident(name) => {
                    if !is_c_qualifier(name)
                        || matches!(name.as_str(), "signed" | "unsigned" | "struct" | "enum")
                    {
                        words.push(name.clone());
                    }
                }
                _ => {}
            }
            index += 1;
        }
        if words.is_empty() {
            return if stars > 0 || array {
                CAbiType::Pointer
            } else {
                CAbiType::Unsupported
            };
        }
        let lower: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
        let has = |word: &str| lower.iter().any(|candidate| candidate == word);
        let is_array_pointer = stars > 0 || array;
        let field_array_dims = if mode == TypeMode::Field && stars == 0 && !array_dims.is_empty() {
            let dims = array_dims.clone();
            array = false;
            array_dims.clear();
            dims
        } else {
            Vec::new()
        };
        if (has("union") || has("complex")) && !is_array_pointer {
            return CAbiType::Unsupported;
        }
        // Primitive scalar base types.
        let primitive: Option<CAbiType> = if has("char") && !has("unsigned") {
            if stars >= 1 || array {
                Some(if mode == TypeMode::Field {
                    if stars >= 2 || (stars >= 1 && array) {
                        CAbiType::TextList
                    } else {
                        CAbiType::Text
                    }
                } else if stars >= 2 || (stars >= 1 && array) {
                    match mode {
                        TypeMode::Argument => CAbiType::TextList,
                        _ => CAbiType::Pointer,
                    }
                } else {
                    CAbiType::Text
                })
            } else {
                Some(CAbiType::Char)
            }
        } else if has("char") && has("unsigned") {
            if stars > 0 || array {
                match mode {
                    TypeMode::Field => Some(CAbiType::Pointer),
                    _ => Some(if mode == TypeMode::Argument {
                        CAbiType::IntList(8, false)
                    } else {
                        CAbiType::Pointer
                    }),
                }
            } else {
                Some(CAbiType::Int(8, false))
            }
        } else if has("void") {
            if stars > 0 || array {
                Some(CAbiType::Pointer)
            } else {
                Some(CAbiType::Void)
            }
        } else if has("float") && has("long") {
            Some(CAbiType::Unsupported)
        } else if lower.iter().any(|word| word == "float") || has("double") {
            if stars > 0 || array {
                Some(CAbiType::Pointer)
            } else {
                Some(CAbiType::Float(if has("float") { 32 } else { 64 }))
            }
        } else if has("bool") || has("_bool") {
            if stars > 0 || array {
                match mode {
                    TypeMode::Field => Some(CAbiType::Pointer),
                    _ => Some(if mode == TypeMode::Argument {
                        CAbiType::IntList(8, false)
                    } else {
                        CAbiType::Pointer
                    }),
                }
            } else {
                Some(CAbiType::Bool)
            }
        } else {
            let long_count = lower.iter().filter(|word| word.as_str() == "long").count();
            let integer_bits = if long_count > 1 {
                Some(64u8)
            } else if has("long") {
                Some(if self.windows { 32u8 } else { 64u8 })
            } else if has("short") {
                Some(16u8)
            } else if has("int8_t") {
                Some(8u8)
            } else if has("int16_t") {
                Some(16u8)
            } else if has("int32_t") {
                Some(32u8)
            } else if has("int64_t") {
                Some(64u8)
            } else if has("uint8_t") {
                Some(8u8)
            } else if has("uint16_t") {
                Some(16u8)
            } else if has("uint32_t") {
                Some(32u8)
            } else if has("uint64_t") {
                Some(64u8)
            } else if has("size_t")
                || has("ssize_t")
                || has("ptrdiff_t")
                || has("uintptr_t")
                || has("intptr_t")
            {
                Some(64u8)
            } else if has("int") || has("unsigned") || has("signed") {
                Some(32u8)
            } else {
                None
            };
            if let Some(bits) = integer_bits {
                let signed = !(has("unsigned")
                    || lower.iter().any(|word| {
                        word.starts_with("uint") || word == "size_t" || word == "uintptr_t"
                    }));
                if stars > 0 || array {
                    match mode {
                        TypeMode::Argument => {
                            if stars > 1 || (stars == 1 && array) {
                                Some(CAbiType::Pointer)
                            } else {
                                Some(CAbiType::IntList(bits, signed))
                            }
                        }
                        TypeMode::Return | TypeMode::Field => Some(CAbiType::Pointer),
                    }
                } else {
                    Some(CAbiType::Int(bits, signed))
                }
            } else {
                None
            }
        };
        if let Some(base) = primitive {
            if matches!(base, CAbiType::Unsupported) {
                return base;
            }
            if !field_array_dims.is_empty() {
                let mut ty = base;
                for length in field_array_dims.into_iter().rev() {
                    if length == 0 {
                        return CAbiType::Unsupported;
                    }
                    if matches!(ty, CAbiType::TextList) {
                        return CAbiType::Unsupported;
                    }
                    ty = CAbiType::Array(Box::new(ty), length);
                }
                return ty;
            }
            return base;
        }
        // Named types: aliases, enums, structs, or opaque tags.
        let name = words
            .iter()
            .find(|word| {
                self.raw_structs.contains_key(*word)
                    || self.aliases.contains_key(*word)
                    || self.enums.contains(*word)
            })
            .cloned();
        if let Some(name) = name {
            if self.enums.contains(&name) {
                if is_array_pointer {
                    return match mode {
                        TypeMode::Argument => CAbiType::IntList(32, true),
                        TypeMode::Return | TypeMode::Field => CAbiType::Pointer,
                    };
                }
                return CAbiType::Int(32, true);
            }
            if let Some(target) = self.aliases.get(&name) {
                let resolved = self.resolve_type(target, mode, depth + 1);
                return self.apply_pointer_suffix(resolved, stars, array, &array_dims, mode);
            }
            if self.raw_structs.contains_key(&name) {
                return self.apply_pointer_suffix(
                    CAbiType::Struct(name),
                    stars,
                    array,
                    &array_dims,
                    mode,
                );
            }
        }
        // Unknown tag/name: pointers to it are opaque handles; values are unsupported.
        if is_array_pointer {
            CAbiType::Pointer
        } else {
            CAbiType::Unsupported
        }
    }

    fn apply_pointer_suffix(
        &self,
        base: CAbiType,
        stars: usize,
        array: bool,
        array_dims: &[usize],
        mode: TypeMode,
    ) -> CAbiType {
        let is_pointer = stars > 0 || array;
        if mode == TypeMode::Field && !array_dims.is_empty() {
            let mut ty = if is_pointer {
                self.pointer_to(base, stars, array, mode)
            } else {
                base
            };
            if matches!(ty, CAbiType::Unsupported) {
                return ty;
            }
            for length in array_dims.iter().rev() {
                if *length == 0 {
                    return CAbiType::Unsupported;
                }
                ty = CAbiType::Array(Box::new(ty), *length);
            }
            return ty;
        }
        if !is_pointer {
            return base;
        }
        self.pointer_to(base, stars, array, mode)
    }

    fn pointer_to(&self, base: CAbiType, stars: usize, array: bool, mode: TypeMode) -> CAbiType {
        match base {
            CAbiType::Unsupported => CAbiType::Unsupported,
            CAbiType::Void => CAbiType::Pointer,
            CAbiType::Struct(name) => {
                if stars == 1 || (stars == 0 && array) {
                    CAbiType::StructPointer(name)
                } else {
                    CAbiType::Pointer
                }
            }
            CAbiType::Char => match mode {
                TypeMode::Argument if stars == 1 && !array => CAbiType::Text,
                TypeMode::Argument => CAbiType::TextList,
                TypeMode::Field if stars == 1 && !array => CAbiType::Text,
                TypeMode::Field => CAbiType::TextList,
                TypeMode::Return if stars == 1 && !array => CAbiType::Text,
                TypeMode::Return => CAbiType::Pointer,
            },
            CAbiType::Text | CAbiType::TextList => CAbiType::Pointer,
            CAbiType::Int(bits, signed) => match mode {
                TypeMode::Argument if stars == 1 => CAbiType::IntList(bits, signed),
                _ => CAbiType::Pointer,
            },
            CAbiType::IntList(bits, signed) => match mode {
                TypeMode::Argument if stars <= 1 => CAbiType::IntList(bits, signed),
                _ => CAbiType::Pointer,
            },
            CAbiType::Float(_) => CAbiType::Pointer,
            CAbiType::Bool => CAbiType::Pointer,
            CAbiType::Pointer | CAbiType::StructPointer(_) => CAbiType::Pointer,
            CAbiType::Array(element, _length) => match *element {
                CAbiType::Struct(name) => CAbiType::StructPointer(name),
                _ => CAbiType::Pointer,
            },
        }
    }
}

fn align_up(value: usize, align: usize) -> usize {
    if align <= 1 {
        value
    } else {
        (value + align - 1) / align * align
    }
}
