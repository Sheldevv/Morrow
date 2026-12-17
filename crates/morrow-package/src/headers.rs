use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use morrow_syntax::{
    Attribute, EnumDecl, FnDecl, Item, ItemKind, Param, Program, StructDecl, TypeExpr, TypeKind,
    Visibility,
};

use crate::error::PackageError;
use crate::manifest::PackageInfo;

pub const HEADER_FORMAT: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocParam {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    #[serde(default)]
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocBlock {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub params: BTreeMap<String, DocParam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns: Option<String>,
    #[serde(default)]
    pub throws: Vec<String>,
    #[serde(default)]
    pub examples: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(default)]
    pub see: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub internal: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeaderItem {
    pub name: String,
    pub kind: String,
    pub signature: String,
    pub docs: DocBlock,
    pub deprecated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiHeader {
    pub format: u32,
    pub package: PackageInfo,
    pub items: Vec<HeaderItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocWarning {
    pub item: String,
    pub message: String,
}

impl ApiHeader {
    pub fn to_json_pretty(&self) -> Result<String, PackageError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(text: &str) -> Result<Self, PackageError> {
        let header: ApiHeader = serde_json::from_str(text)?;
        if header.format != HEADER_FORMAT {
            return Err(PackageError::Invalid(format!(
                "unsupported header format {}",
                header.format
            )));
        }
        Ok(header)
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "# {} {}\n\n",
            self.package.name, self.package.version
        ));
        if let Some(description) = &self.package.description {
            out.push_str(description);
            out.push_str("\n\n");
        }
        out.push_str(&format!("Package kind: `{}`\n\n", self.package.kind));
        for item in &self.items {
            out.push_str(&format!(
                "## {}\n\n```morrow\n{}\n```\n\n",
                item.name, item.signature
            ));
            if item.deprecated {
                out.push_str("**Deprecated.**");
                if let Some(reason) = &item.docs.deprecated {
                    if reason != "deprecated" {
                        out.push(' ');
                        out.push_str(reason);
                    }
                }
                out.push_str("\n\n");
            }
            if !item.docs.summary.is_empty() {
                out.push_str(&item.docs.summary);
                out.push_str("\n\n");
            }
            if !item.docs.params.is_empty() {
                out.push_str("| Parameter | Type | Description |\n|---|---|---|\n");
                for (name, param) in &item.docs.params {
                    out.push_str(&format!(
                        "| `{name}` | `{}` | {} |\n",
                        param.ty.clone().unwrap_or_else(|| "?".into()),
                        param.text.replace('|', "\\|")
                    ));
                }
                out.push('\n');
            }
            if let Some(returns) = &item.docs.returns {
                out.push_str(&format!("**Returns:** {returns}\n\n"));
            }
            for thrown in &item.docs.throws {
                out.push_str(&format!("**Throws:** {thrown}\n\n"));
            }
            if let Some(since) = &item.docs.since {
                out.push_str(&format!("**Since:** {since}\n\n"));
            }
            if !item.docs.see.is_empty() {
                out.push_str(&format!("**See also:** {}\n\n", item.docs.see.join(", ")));
            }
            if let Some(author) = &item.docs.author {
                out.push_str(&format!("**Author:** {author}\n\n"));
            }
            if item.docs.internal {
                out.push_str("**Internal API.**\n\n");
            }
            for example in &item.docs.examples {
                out.push_str(&format!("**Example**\n\n```morrow\n{example}\n```\n\n"));
            }
        }
        out
    }
}

pub fn generate_header(
    manifest: &crate::manifest::PackageManifest,
    program: &Program,
    source: &str,
) -> Result<ApiHeader, PackageError> {
    let comments = collect_doc_blocks(source);
    let mut items = Vec::new();
    for item in &program.items {
        if item.visibility != Visibility::Public {
            continue;
        }
        if let ItemKind::Extend(extend) = &item.kind {
            let target = format_type(&extend.target);
            for method in &extend.methods {
                let mut docs = doc_for_span(method.span.start, &comments, source);
                // Methods have no visibility keyword of their own; a public
                // extension makes its methods public API.
                merge_attributes(&mut docs, &[]);
                items.push(HeaderItem {
                    name: format!("{target}.{}", method.name),
                    kind: "method".into(),
                    signature: method_signature(&target, method),
                    deprecated: docs.deprecated.is_some(),
                    docs,
                });
            }
            continue;
        }
        let Some((name, kind, signature)) = item_signature(item) else {
            continue;
        };
        let mut docs = doc_for_item(item, &comments, source);
        merge_attributes(&mut docs, &item.attributes);
        let deprecated = docs.deprecated.is_some()
            || item
                .attributes
                .iter()
                .any(|attribute| attribute.is("deprecated"));
        items.push(HeaderItem {
            name,
            kind,
            signature,
            docs,
            deprecated,
        });
    }
    items.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.kind.cmp(&right.kind))
    });
    Ok(ApiHeader {
        format: HEADER_FORMAT,
        package: manifest.package.clone(),
        items,
    })
}

fn item_signature(item: &Item) -> Option<(String, String, String)> {
    match &item.kind {
        ItemKind::Function(function) => Some((
            function.name.clone(),
            "fn".into(),
            function_signature(function),
        )),
        ItemKind::Struct(decl) => Some((decl.name.clone(), "type".into(), struct_signature(decl))),
        ItemKind::Enum(decl) => Some((decl.name.clone(), "enum".into(), enum_signature(decl))),
        ItemKind::Constant(constant) => Some((
            constant.name.clone(),
            "const".into(),
            format!(
                "const {}{}",
                constant.name,
                constant
                    .ty
                    .as_ref()
                    .map(|ty| format!(": {}", format_type(ty)))
                    .unwrap_or_default()
            ),
        )),
        _ => None,
    }
}

fn method_signature(target: &str, function: &FnDecl) -> String {
    function_signature(function).replacen("fn ", &format!("fn {target}."), 1)
}

fn function_signature(function: &FnDecl) -> String {
    let generics = if function.generics.is_empty() {
        String::new()
    } else {
        format!("<{}>", function.generics.join(", "))
    };
    let params = function
        .params
        .iter()
        .map(format_param)
        .collect::<Vec<_>>()
        .join(", ");
    let ret = function
        .ret
        .as_ref()
        .map(|ty| format!(" -> {}", format_type(ty)))
        .unwrap_or_default();
    let throws = if function.throws.is_empty() {
        String::new()
    } else {
        format!(
            " throws {}",
            function
                .throws
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!("fn {}{generics}({params}){ret}{throws}", function.name)
}

fn struct_signature(decl: &StructDecl) -> String {
    match &decl.kind {
        morrow_syntax::StructKind::Product => {
            let fields = decl
                .fields
                .iter()
                .map(|field| format!("{}: {}", field.name, format_type(&field.ty)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("type {} = {{ {fields} }}", decl.name)
        }
        morrow_syntax::StructKind::Distinct(ty) => {
            format!("type {} = distinct {}", decl.name, format_type(ty))
        }
        morrow_syntax::StructKind::Alias(ty) => {
            format!("type {} = {}", decl.name, format_type(ty))
        }
    }
}

fn enum_signature(decl: &EnumDecl) -> String {
    let variants = decl
        .variants
        .iter()
        .map(|variant| match &variant.fields {
            morrow_syntax::VariantFields::Unit => variant.name.clone(),
            morrow_syntax::VariantFields::Tuple(types) => format!(
                "{}({})",
                variant.name,
                types.iter().map(format_type).collect::<Vec<_>>().join(", ")
            ),
            morrow_syntax::VariantFields::Named(fields) => format!(
                "{} {{ {} }}",
                variant.name,
                fields
                    .iter()
                    .map(|field| format!("{}: {}", field.name, format_type(&field.ty)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("enum {} {{ {variants} }}", decl.name)
}

fn format_param(param: &Param) -> String {
    let variadic = if param.variadic { "..." } else { "" };
    // `format_type` already renders `view T` and `mut T`; adding the mode
    // again would produce `view self: view Point`.
    format!("{}: {}{variadic}", param.name, format_type(&param.ty))
}

pub fn format_type(ty: &TypeExpr) -> String {
    match &ty.kind {
        TypeKind::Path { path, args } => {
            let base = path.join(".");
            if args.is_empty() {
                base
            } else {
                format!(
                    "{base}<{}>",
                    args.iter().map(format_type).collect::<Vec<_>>().join(", ")
                )
            }
        }
        TypeKind::Read(inner) => format!("view {}", format_type(inner)),
        TypeKind::Write(inner) => format!("mut {}", format_type(inner)),
        TypeKind::Function {
            params,
            ret,
            throws,
        } => {
            let params = params
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ");
            let throws = if throws.is_empty() {
                String::new()
            } else {
                format!(
                    " throws {}",
                    throws
                        .iter()
                        .map(format_type)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            format!("fn({params}) -> {}{throws}", format_type(ret))
        }
        TypeKind::Tuple(items) => format!(
            "({})",
            items.iter().map(format_type).collect::<Vec<_>>().join(", ")
        ),
        TypeKind::Array(inner, length) => format!("{}[{length}]", format_type(inner)),
        TypeKind::Slice(inner) => format!("{}[]", format_type(inner)),
        TypeKind::Map(key, value) => {
            format!("{{{}: {}}}", format_type(key), format_type(value))
        }
        TypeKind::Dyn(traits) => format!("dyn {}", traits.join(" + ")),
        TypeKind::Option(inner) => format!("{}?", format_type(inner)),
    }
}

pub fn validate_docs(header: &ApiHeader) -> Vec<DocWarning> {
    let mut warnings = Vec::new();
    for item in &header.items {
        if item.kind != "fn" && item.kind != "method" {
            continue;
        }
        let params = signature_params(&item.signature);
        if let Some(returns) = &item.docs.returns {
            let declared = signature_return(&item.signature);
            if let (Some(doc_ty), Some(declared)) = (leading_type(returns), declared) {
                if normalize_type(doc_ty) != normalize_type(declared) {
                    warnings.push(DocWarning {
                        item: item.name.clone(),
                        message: format!(
                            "`{}` documents return type `{doc_ty}`, but the declaration uses `{declared}`",
                            item.name
                        ),
                    });
                }
            }
        }
        for (name, doc) in &item.docs.params {
            let Some(expected) = params.get(name) else {
                warnings.push(DocWarning {
                    item: item.name.clone(),
                    message: format!("`{}` documents unknown parameter `{name}`", item.name),
                });
                continue;
            };
            if let Some(ty) = &doc.ty {
                if normalize_type(ty) != normalize_type(expected) {
                    warnings.push(DocWarning {
                        item: item.name.clone(),
                        message: format!(
                            "`{}` documents parameter `{name}` as `{ty}`, but the declaration uses `{expected}`",
                            item.name
                        ),
                    });
                }
            }
        }
    }
    warnings
}

fn leading_type(text: &str) -> Option<&str> {
    let text = text.trim();
    let after = text.strip_prefix('{')?;
    let end = after.find('}')?;
    Some(after[..end].trim())
}

fn signature_return(signature: &str) -> Option<&str> {
    let (_, after) = signature.split_once("->")?;
    let value = after.trim();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn signature_params(signature: &str) -> BTreeMap<String, String> {
    let Some(start) = signature.find('(') else {
        return BTreeMap::new();
    };
    let Some(end) = signature.rfind(')') else {
        return BTreeMap::new();
    };
    if end <= start {
        return BTreeMap::new();
    }
    let mut params = BTreeMap::new();
    for part in split_top_level(&signature[start + 1..end]) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((name, ty)) = part.split_once(':') {
            let name = name
                .trim()
                .trim_start_matches("view ")
                .trim_start_matches("mut ")
                .trim();
            params.insert(name.to_string(), ty.trim().to_string());
        }
    }
    params
}

fn split_top_level(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0_i32;
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        match ch {
            '<' | '(' | '{' | '[' => depth += 1,
            '>' | ')' | '}' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..index].to_string());
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].to_string());
    parts
}

fn normalize_type(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[derive(Clone, Debug)]
struct DocComment {
    end: usize,
    docs: DocBlock,
}

fn collect_doc_blocks(source: &str) -> Vec<DocComment> {
    let mut comments = Vec::new();
    let mut offset = 0;
    let mut lines = source.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let line_start = offset;
        offset += line.len();
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("///") {
            let mut text = format!("{}\n", rest.strip_prefix(' ').unwrap_or(rest));
            let mut end = offset;
            while let Some(next) = lines.peek() {
                let next_trimmed = next.trim_start();
                let Some(next_rest) = next_trimmed.strip_prefix("///") else {
                    break;
                };
                let next_line = lines.next().expect("peeked line");
                end += next_line.len();
                text.push_str(next_rest.strip_prefix(' ').unwrap_or(next_rest));
                if !next_line.ends_with('\n') {
                    text.push('\n');
                }
            }
            offset = end;
            comments.push(DocComment {
                end,
                docs: parse_jsdoc(&text),
            });
            continue;
        }
        if trimmed.starts_with("/**") {
            let mut text = String::new();
            let mut end = offset;
            let mut current = trimmed;
            loop {
                if let Some(rest) = current.strip_prefix("/**") {
                    text.push_str(rest);
                } else if let Some(rest) = current.strip_prefix('*') {
                    text.push_str(rest);
                } else {
                    text.push_str(current);
                }
                if current.contains("*/") {
                    break;
                }
                let Some(next) = lines.next() else {
                    break;
                };
                end += next.len();
                current = next;
            }
            if let Some(end_marker) = text.find("*/") {
                text.truncate(end_marker);
            }
            offset = end;
            comments.push(DocComment {
                end,
                docs: parse_jsdoc(&text),
            });
            continue;
        }
        let _ = line_start;
    }
    comments
}

fn doc_for_item(item: &Item, comments: &[DocComment], source: &str) -> DocBlock {
    doc_for_span(item.span.start, comments, source)
}

fn doc_for_span(start: usize, comments: &[DocComment], source: &str) -> DocBlock {
    let mut best: Option<&DocComment> = None;
    for comment in comments {
        if comment.end > start {
            continue;
        }
        let gap = &source[comment.end..start];
        // Only attributes may sit between a doc block and its item. A blank
        // line is allowed, but code from an earlier item is not.
        let only_attributes = gap.lines().all(|line| {
            let line = line.trim();
            line.is_empty() || line.starts_with('@') || line == "pub"
        });
        if only_attributes && best.is_none_or(|current| current.end < comment.end) {
            best = Some(comment);
        }
    }
    best.map(|comment| comment.docs.clone()).unwrap_or_default()
}

fn merge_attributes(docs: &mut DocBlock, attributes: &[Attribute]) {
    for attribute in attributes {
        match attribute.name.as_str() {
            "doc" => {
                if docs.summary.is_empty() {
                    if let Some(text) = attribute.args.first() {
                        docs.summary = text.clone();
                    }
                }
            }
            "param" => {
                if let (Some(name), Some(text)) = (attribute.args.first(), attribute.args.get(1)) {
                    docs.params.entry(name.clone()).or_insert(DocParam {
                        ty: None,
                        text: text.clone(),
                    });
                }
            }
            "returns" => {
                if docs.returns.is_none() {
                    docs.returns = attribute.args.first().cloned();
                }
            }
            "deprecated" => {
                if docs.deprecated.is_none() {
                    docs.deprecated = Some(
                        attribute
                            .args
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "deprecated".into()),
                    );
                }
            }
            "since" => {
                if docs.since.is_none() {
                    docs.since = attribute.args.first().cloned();
                }
            }
            "internal" => docs.internal = true,
            _ => {}
        }
    }
}

fn parse_jsdoc(text: &str) -> DocBlock {
    let text = text.trim();
    let text = text.strip_prefix("/**").unwrap_or(text);
    let text = text.strip_suffix("*/").unwrap_or(text);
    let mut docs = DocBlock::default();
    let mut summary = Vec::new();
    let mut current_tag: Option<(String, String)> = None;
    let mut examples: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line
            .trim()
            .strip_prefix('*')
            .unwrap_or(raw_line.trim())
            .trim();
        if let Some(tag_line) = line.strip_prefix('@') {
            flush_tag(&mut docs, &mut examples, current_tag.take());
            let (tag, rest) = tag_line
                .split_once(char::is_whitespace)
                .map(|(tag, rest)| (tag, rest.trim()))
                .unwrap_or((tag_line, ""));
            current_tag = Some((tag.to_string(), rest.to_string()));
        } else if let Some((tag, rest)) = &mut current_tag {
            if tag == "example" {
                if !rest.is_empty() {
                    rest.push('\n');
                }
                rest.push_str(line);
            } else if !line.is_empty() {
                if !rest.is_empty() {
                    rest.push(' ');
                }
                rest.push_str(line);
            }
        } else if !line.is_empty() {
            summary.push(line.to_string());
        }
    }
    flush_tag(&mut docs, &mut examples, current_tag.take());
    docs.summary = summary.join(" ");
    docs.examples = examples;
    docs
}

fn flush_tag(docs: &mut DocBlock, examples: &mut Vec<String>, tag: Option<(String, String)>) {
    let Some((tag, rest)) = tag else {
        return;
    };
    match tag.as_str() {
        "param" => {
            let (ty, name, text) = parse_param(&rest);
            if let Some(name) = name {
                docs.params.insert(name, DocParam { ty, text });
            }
        }
        "returns" | "return" => docs.returns = Some(rest),
        "throws" => docs.throws.push(rest),
        "example" => examples.push(rest.trim_end().to_string()),
        "deprecated" => docs.deprecated = Some(rest),
        "since" => docs.since = Some(rest),
        "see" => docs.see.push(rest),
        "author" => docs.author = Some(rest),
        "internal" => docs.internal = true,
        "type" => {
            if docs.returns.is_none() {
                docs.returns = Some(rest);
            }
        }
        _ => {}
    }
}

fn parse_param(text: &str) -> (Option<String>, Option<String>, String) {
    let mut rest = text.trim();
    let ty = if let Some(after) = rest.strip_prefix('{') {
        if let Some(end) = after.find('}') {
            let ty = after[..end].trim().to_string();
            rest = after[end + 1..].trim();
            Some(ty)
        } else {
            None
        }
    } else {
        None
    };
    let mut pieces = rest.splitn(2, char::is_whitespace);
    let name = pieces
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let mut body = pieces.next().unwrap_or("").trim();
    if let Some(stripped) = body.strip_prefix('-') {
        body = stripped.trim_start();
    }
    (ty, name, body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsdoc_tags_are_parsed() {
        let docs = parse_jsdoc(
            "/**\n * Adds two numbers.\n *\n * @param {Int} a - First.\n * @param {Int} b - Second.\n * @returns {Int} Sum.\n * @deprecated use add2\n * @example add(1, 2)\n */",
        );
        assert_eq!(docs.summary, "Adds two numbers.");
        assert_eq!(docs.params["a"].ty.as_deref(), Some("Int"));
        assert_eq!(docs.params["b"].text, "Second.");
        assert_eq!(docs.returns.as_deref(), Some("{Int} Sum."));
        assert_eq!(docs.deprecated.as_deref(), Some("use add2"));
        assert_eq!(docs.examples, vec!["add(1, 2)"]);
    }
}
