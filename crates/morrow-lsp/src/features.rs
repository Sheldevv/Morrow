//! Editor features on top of the checked program.
//!
//! Everything here is file-local and synchronous: the server owns the document,
//! runs the real parser and checker, and answers completion, hover, signature
//! help, inlay hints, definitions, document symbols and semantic tokens from
//! the same AST. There is no second grammar.

use std::collections::{HashMap, HashSet};

use morrow_diagnostics::{Severity, Span};
use morrow_semantics::{CheckConfig, Ty, UnqualifiedImport};
use morrow_syntax::lexer::Punct;
use morrow_syntax::{
    lex, Block, Expr, ExprKind, FnBody, FnDecl, ItemKind, OopMode, PatternKind, StmtKind, Token,
    TokenKind,
};

use crate::builtins;
use crate::json::Json;
use crate::project::ExternalModule;
use crate::symbols::{type_text, SymbolKind, Symbols};
use crate::text::LineIndex;
use crate::{analyze_with_config, Analysis};
use morrow_syntax::ast::{StructKind, StructRepr};

pub const TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "event",
    "function",
    "method",
    "macro",
    "keyword",
    "modifier",
    "comment",
    "string",
    "number",
    "regexp",
    "operator",
    "decorator",
];

pub const TOKEN_MODIFIERS: &[&str] = &[
    "declaration",
    "definition",
    "readonly",
    "static",
    "deprecated",
    "documentation",
];

#[derive(Clone, Debug)]
pub struct Comment {
    pub span: Span,
    pub doc: bool,
}

pub struct Document {
    pub uri: String,
    pub source: String,
    pub analysis: Analysis,
    pub symbols: Symbols,
    pub index: LineIndex,
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    /// Project dependency and source modules available to this document. The
    /// order matches the `ModuleApi` list used by the checker.
    pub modules: Vec<ExternalModule>,
    /// Namespace aliases and module paths that name a module prefix.
    pub imports: HashMap<String, usize>,
    /// Modules whose visible declarations are available without a prefix.
    pub unqualified: Vec<UnqualifiedImport>,
    /// Package modules discoverable without an import in Project/Hybrid mode.
    pub project_wide: Vec<usize>,
    pub local_package: Option<String>,
    /// Diagnostics from the shared project loader (for example package cycles).
    pub extra_diagnostics: Vec<morrow_diagnostics::Diagnostic>,
}

impl Document {
    #[allow(dead_code)]
    pub fn new(uri: String, source: String, library: bool) -> Document {
        Document::new_with_modules(uri, source, library, Vec::new())
    }

    pub fn new_with_modules(
        uri: String,
        source: String,
        library: bool,
        modules: Vec<ExternalModule>,
    ) -> Document {
        Document::new_with_project(
            uri,
            source,
            library,
            modules,
            CheckConfig::default(),
            Vec::new(),
        )
    }

    pub fn new_with_project(
        uri: String,
        source: String,
        library: bool,
        modules: Vec<ExternalModule>,
        config: CheckConfig,
        extra_diagnostics: Vec<morrow_diagnostics::Diagnostic>,
    ) -> Document {
        let mode = config.oop_mode;
        let analysis = analyze_with_config(&source, library, &modules, config);
        let symbols = Symbols::collect(&analysis.program, &source, &analysis.types);
        let index = LineIndex::new(&source);
        let tokens = lex(&source).tokens;
        let comments = collect_comments(&source, &tokens);
        let mut imports: HashMap<String, usize> = HashMap::new();
        let resolved = analysis.resolved_imports.clone();
        let local_package = resolved.local_package.clone().or_else(|| {
            analysis
                .program
                .package
                .as_ref()
                .map(|package| package.path.join("."))
        });
        let mut unqualified = resolved.unqualified.clone();
        let mut imported_modules = resolved.imported_modules.clone();
        for (alias, indices) in &resolved.aliases {
            if let Some(&module_index) = indices.first() {
                imports.insert(alias.clone(), module_index);
            }
        }
        // When the edited source has syntax errors the checker does not run,
        // so derive completion hints from the parsed import declarations. This
        // is only a tooling fallback; diagnostics and saved files always use
        // the shared checker's resolved imports.
        if analysis.parse_failed
            && resolved.aliases.is_empty()
            && resolved.unqualified.is_empty()
            && resolved.imported_modules.is_empty()
        {
            derive_fallback_imports(
                &analysis.program,
                &modules,
                mode,
                &mut imports,
                &mut unqualified,
                &mut imported_modules,
            );
        }
        if mode.allows_packages() {
            for (module_index, module) in modules.iter().enumerate() {
                if module.api.is_package
                    && !module.api.is_dependency
                    && !imported_modules.contains(&module_index)
                {
                    imported_modules.push(module_index);
                }
            }
        }
        for module_index in imported_modules {
            let Some(module) = modules.get(module_index) else {
                continue;
            };
            imports
                .entry(module.primary.clone())
                .or_insert(module_index);
            for name in &module.names {
                imports.entry(name.clone()).or_insert(module_index);
            }
        }
        let project_wide: Vec<usize> = if mode.discovers_project_wide() {
            modules
                .iter()
                .enumerate()
                .filter(|(_, module)| module.api.is_package && !module.api.is_dependency)
                .map(|(module_index, _)| module_index)
                .collect()
        } else {
            Vec::new()
        };
        Document {
            uri,
            source,
            analysis,
            symbols,
            index,
            tokens,
            comments,
            modules,
            imports,
            unqualified,
            project_wide,
            local_package,
            extra_diagnostics,
        }
    }

    /// Whether a module declaration is visible to this file.
    pub fn module_visible(&self, module_index: usize, symbol: &crate::symbols::Symbol) -> bool {
        let Some(module) = self.modules.get(module_index) else {
            return false;
        };
        // Record fields are part of their type's surface: the checker does not
        // hide fields of a visible record type, and neither does completion.
        if symbol.kind == SymbolKind::Field {
            let Some(container) = symbol.container.as_deref() else {
                return false;
            };
            return module.api.has_type(container)
                && module
                    .api
                    .name_visible_to(container, self.local_package.as_deref())
                && !module.api.ambiguous.contains(container);
        }
        if !module
            .api
            .name_visible_to(&symbol.name, self.local_package.as_deref())
        {
            return false;
        }
        if module.api.ambiguous.contains(&symbol.name) {
            return false;
        }
        matches!(
            symbol.visibility,
            morrow_syntax::Visibility::Public | morrow_syntax::Visibility::Package
        )
    }

    /// Whether an unqualified import exposes `name` from `module_index`.
    pub fn exposes_unqualified(&self, module_index: usize, name: &str) -> bool {
        self.unqualified.iter().any(|entry| {
            entry.module == module_index
                && entry
                    .selected
                    .as_deref()
                    .is_none_or(|selected| selected == name)
        }) || self.project_wide.contains(&module_index)
    }

    fn unqualified_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = self.unqualified.iter().map(|entry| entry.module).collect();
        for &index in &self.project_wide {
            if !indices.contains(&index) {
                indices.push(index);
            }
        }
        indices
    }

    /// Dotted identifier path immediately left of `dot`, such as `std.text`.
    fn dotted_name_before(&self, dot: usize) -> Option<String> {
        let before = self.source.get(..dot)?.trim_end();
        let bytes = before.as_bytes();
        let mut end = before.len();
        let mut segments = Vec::new();
        loop {
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let segment_end = end;
            while end > 0 && (bytes[end - 1].is_ascii_alphanumeric() || bytes[end - 1] == b'_') {
                end -= 1;
            }
            if end == segment_end {
                break;
            }
            segments.push(before[end..segment_end].to_string());
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            if end > 0 && bytes[end - 1] == b'.' {
                end -= 1;
                continue;
            }
            break;
        }
        segments.reverse();
        (!segments.is_empty()).then(|| segments.join("."))
    }

    /// Module index and member path immediately left of `dot`, when the
    /// expression starts with an alias or a module/package path.
    fn qualified_before(&self, dot: usize) -> Option<(usize, Vec<String>)> {
        let before = self.source.get(..dot)?.trim_end();
        let bytes = before.as_bytes();
        let mut segments: Vec<String> = Vec::new();
        let mut end = before.len();
        loop {
            if end == 0 {
                break;
            }
            let mut start = end;
            while start > 0
                && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_')
            {
                start -= 1;
            }
            if start == end {
                break;
            }
            segments.push(before[start..end].to_string());
            end = start;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            if end > 0 && bytes[end - 1] == b'.' {
                end -= 1;
                while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                    end -= 1;
                }
                continue;
            }
            break;
        }
        segments.reverse();
        for split in (1..=segments.len()).rev() {
            let prefix = segments[..split].join(".");
            if let Some(&module_index) = self.imports.get(&prefix) {
                return Some((module_index, segments[split..].to_vec()));
            }
        }
        None
    }

    fn module_symbol(&self, module_index: usize, name: &str) -> Option<&crate::symbols::Symbol> {
        let items = &self.modules.get(module_index)?.symbols.items;
        let order = |kind: SymbolKind| match kind {
            SymbolKind::Function => 0,
            SymbolKind::Type | SymbolKind::Enum => 1,
            SymbolKind::Constant => 2,
            SymbolKind::Method => 3,
            SymbolKind::Field => 4,
            SymbolKind::Variant => 5,
            _ => 6,
        };
        items
            .iter()
            .filter(|symbol| symbol.name == name && self.module_visible(module_index, symbol))
            .min_by_key(|symbol| order(symbol.kind))
    }

    fn module_variant(
        &self,
        module_index: usize,
        enum_name: &str,
        variant: &str,
    ) -> Option<&crate::symbols::Symbol> {
        self.modules
            .get(module_index)?
            .symbols
            .items
            .iter()
            .find(|symbol| {
                symbol.kind == SymbolKind::Variant
                    && symbol.name == variant
                    && symbol.container.as_deref() == Some(enum_name)
            })
    }

    fn external_function(&self, name: &str) -> Option<&crate::symbols::Symbol> {
        let mut indices = self.unqualified_indices();
        for index in self.imports.values() {
            if !indices.contains(index) {
                indices.push(*index);
            }
        }
        for index in indices {
            let Some(module) = self.modules.get(index) else {
                continue;
            };
            if !self.exposes_unqualified(index, name) {
                continue;
            }
            if let Some(symbol) = module.symbols.items.iter().find(|symbol| {
                symbol.name == name
                    && symbol.kind == SymbolKind::Function
                    && self.module_visible(index, symbol)
            }) {
                return Some(symbol);
            }
        }
        None
    }

    fn unqualified_member(&self, container: &str, member: &str) -> Option<&crate::symbols::Symbol> {
        for index in self.unqualified_indices() {
            let Some(module) = self.modules.get(index) else {
                continue;
            };
            if !self.exposes_unqualified(index, container) {
                continue;
            }
            let has_type = module.symbols.items.iter().any(|symbol| {
                symbol.name == container
                    && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Enum)
                    && self.module_visible(index, symbol)
            });
            if !has_type {
                continue;
            }
            if let Some(symbol) = module.symbols.items.iter().find(|symbol| {
                symbol.name == member
                    && symbol.container.as_deref() == Some(container)
                    && matches!(symbol.kind, SymbolKind::Variant | SymbolKind::Field)
                    && self.module_visible(index, symbol)
            }) {
                return Some(symbol);
            }
        }
        None
    }

    fn module_file_location(
        &self,
        module_index: usize,
        predicate: &dyn Fn(&crate::symbols::Symbol) -> bool,
    ) -> Option<Json> {
        let module = self.modules.get(module_index)?;
        for file in &module.files {
            for symbol in &file.symbols.items {
                if predicate(symbol) && self.module_visible(module_index, symbol) {
                    return Some(external_file_location(file, symbol));
                }
            }
        }
        None
    }

    /// Definition target for a module-qualified member path.
    fn qualified_module_definition(
        &self,
        module_index: usize,
        rest: &[String],
        word: &str,
    ) -> Option<Json> {
        if rest.is_empty() {
            return self.module_file_location(module_index, &|symbol| {
                symbol.name == word
                    && matches!(
                        symbol.kind,
                        SymbolKind::Function
                            | SymbolKind::Type
                            | SymbolKind::Enum
                            | SymbolKind::Constant
                            | SymbolKind::Module
                    )
            });
        }
        let container = rest.last().map(String::as_str).unwrap_or("");
        self.module_file_location(module_index, &|symbol| {
            symbol.name == word
                && symbol.container.as_deref() == Some(container)
                && matches!(
                    symbol.kind,
                    SymbolKind::Variant | SymbolKind::Field | SymbolKind::Method
                )
        })
    }

    /// Definition target for an unqualified imported or discovered name.
    fn unqualified_definition(&self, word: &str) -> Option<Json> {
        for index in self.unqualified_indices() {
            if !self.exposes_unqualified(index, word) {
                continue;
            }
            if let Some(location) = self.qualified_module_definition(index, &[], word) {
                return Some(location);
            }
        }
        None
    }

    /// Definition target for a method or field on a receiver type.
    fn member_definition(&self, type_name: &str, word: &str) -> Option<Json> {
        for (index, module) in self.modules.iter().enumerate() {
            for file in &module.files {
                for symbol in &file.symbols.items {
                    if symbol.name == word
                        && symbol.container.as_deref() == Some(type_name)
                        && matches!(symbol.kind, SymbolKind::Method | SymbolKind::Field)
                        && self.module_visible(index, symbol)
                    {
                        return Some(external_file_location(file, symbol));
                    }
                }
            }
        }
        None
    }

    fn position(&self, offset: usize) -> Json {
        let (line, character) = self.index.position(&self.source, offset);
        Json::object(vec![
            ("line", Json::Int(line as i64)),
            ("character", Json::Int(character as i64)),
        ])
    }

    fn range(&self, span: Span) -> Json {
        Json::object(vec![
            ("start", self.position(span.start)),
            ("end", self.position(span.end)),
        ])
    }

    pub(crate) fn offset_at(&self, position: &Json) -> usize {
        self.index.offset(
            &self.source,
            position.get("line").and_then(Json::as_u64).unwrap_or(0) as u32,
            position
                .get("character")
                .and_then(Json::as_u64)
                .unwrap_or(0) as u32,
        )
    }

    /// True when `offset` is inside a string, and not inside a `{...}`
    /// interpolation in that string.
    fn is_literal_or_comment(&self, offset: usize) -> bool {
        if self.in_interpolation(offset) {
            return false;
        }
        self.comments
            .iter()
            .any(|comment| comment.span.start <= offset && offset < comment.span.end)
            || self.tokens.iter().any(|token| {
                matches!(
                    token.kind,
                    TokenKind::Text(_)
                        | TokenKind::RawText(_)
                        | TokenKind::Char(_)
                        | TokenKind::Bytes(_)
                ) && token.span.start <= offset
                    && offset < token.span.end
            })
    }

    fn word_at(&self, offset: usize) -> Option<(&str, Span)> {
        let token = self
            .tokens
            .iter()
            .find(|token| token.span.start <= offset && offset < token.span.end)
            .or_else(|| {
                self.tokens
                    .iter()
                    .find(|token| token.span.end == offset && offset > token.span.start)
            })?;
        match &token.kind {
            TokenKind::Ident(name) => Some((name.as_str(), token.span)),
            // The lexer keeps an interpolated string as one token, so find the
            // identifier in the source when the cursor is inside `{...}`.
            TokenKind::Text(_) if self.in_interpolation(offset) => {
                let start = self.source[..offset]
                    .char_indices()
                    .rev()
                    .take_while(|(_, ch)| ch.is_alphanumeric() || *ch == '_')
                    .last()
                    .map(|(index, _)| index)
                    .unwrap_or(offset);
                let end = self.source[offset..]
                    .char_indices()
                    .take_while(|(_, ch)| ch.is_alphanumeric() || *ch == '_')
                    .last()
                    .map(|(index, ch)| offset + index + ch.len_utf8())
                    .unwrap_or(offset);
                (end > start).then(|| (&self.source[start..end], Span::new(start, end)))
            }
            _ => None,
        }
    }

    /// The cursor is inside a `{...}` part of an interpolated string.
    fn in_interpolation(&self, offset: usize) -> bool {
        let Some(token) = self.tokens.iter().find(|token| {
            token.span.start <= offset
                && offset < token.span.end
                && matches!(token.kind, TokenKind::Text(_))
        }) else {
            return false;
        };
        let mut depth = 0i32;
        let mut escaped = false;
        for ch in self.source[token.span.start..offset].chars() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth -= 1,
                ':' if depth == 1 => return false,
                _ => {}
            }
        }
        depth > 0
    }

    /// The type of the expression directly left of a `.` at `dot`.
    fn receiver_type(&self, dot: usize) -> Option<String> {
        let before = self.source.get(..dot)?.trim_end();
        let end = before.len();
        let bytes = before.as_bytes();
        if end == 0 {
            return None;
        }
        if bytes[end - 1] == b')' {
            let mut depth = 1usize;
            let mut index = end - 1;
            while index > 0 {
                index -= 1;
                match bytes[index] {
                    b')' => depth += 1,
                    b'(' => {
                        depth -= 1;
                        if depth == 0 {
                            let name = before[..index].trim_end();
                            let name = name
                                .rsplit(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                                .next()
                                .unwrap_or("");
                            if let Some(symbol) = self.symbols.resolve(name, dot, None) {
                                return symbol.ty.as_ref().map(|ty| ty.base_name());
                            }
                            if let Some(symbol) = self.external_function(name) {
                                return symbol.ty.as_ref().map(|ty| ty.base_name());
                            }
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
        if bytes[end - 1] == b'"' {
            return Some("Text".to_string());
        }
        let start = before
            .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .map(|index| index + 1)
            .unwrap_or(0);
        let name = &before[start..];
        if name.is_empty() {
            return None;
        }
        if builtins::type_doc(name).is_some() {
            return Some(name.to_string());
        }
        if let Some(symbol) = self.symbols.resolve(name, dot, None) {
            if let Some(ty) = &symbol.ty {
                return Some(ty.base_name());
            }
            if matches!(symbol.kind, SymbolKind::Type | SymbolKind::Enum) {
                return Some(symbol.name.clone());
            }
        }
        None
    }

    fn function_decl(&self, name: &str) -> Option<&FnDecl> {
        fn find<'a>(items: &'a [morrow_syntax::Item], name: &str) -> Option<&'a FnDecl> {
            for item in items {
                match &item.kind {
                    ItemKind::Function(function) if function.name == name => return Some(function),
                    ItemKind::Extend(decl) => {
                        if let Some(found) = decl.methods.iter().find(|method| method.name == name)
                        {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        find(&self.analysis.program.items, name)
    }
}

fn find_fallback_module(
    modules: &[ExternalModule],
    path: &[String],
    mode: OopMode,
) -> Option<(usize, usize)> {
    for length in (1..=path.len()).rev() {
        let prefix = path[..length].join(".");
        if let Some(index) = modules
            .iter()
            .position(|module| module.api.is_dependency && module.matches(&prefix))
        {
            return Some((index, length));
        }
        if mode.allows_packages() {
            if let Some(index) = modules.iter().position(|module| {
                module.api.is_package
                    && !module.api.is_dependency
                    && (module.api.package.as_deref() == Some(prefix.as_str())
                        || module.primary == prefix
                        || module.matches(&prefix))
            }) {
                return Some((index, length));
            }
        }
        if let Some(index) = modules.iter().position(|module| {
            !module.api.is_dependency
                && !module.api.is_package
                && module.api.file_module_path.join(".") == prefix
        }) {
            return Some((index, length));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn derive_fallback_imports(
    program: &morrow_syntax::Program,
    modules: &[ExternalModule],
    mode: OopMode,
    imports: &mut HashMap<String, usize>,
    unqualified: &mut Vec<UnqualifiedImport>,
    imported_modules: &mut Vec<usize>,
) {
    for item in &program.items {
        let ItemKind::Use(declaration) = &item.kind else {
            continue;
        };
        for entry in &declaration.items {
            let path = &entry.path;
            if path.is_empty() || path[0] == "std" || path[0] == "crate" {
                continue;
            }
            if entry.glob {
                if let Some((index, consumed)) = find_fallback_module(modules, path, mode) {
                    if consumed == path.len() {
                        if path.len() == 1 {
                            imports.entry(path[0].clone()).or_insert(index);
                        }
                        if !imported_modules.contains(&index) {
                            imported_modules.push(index);
                        }
                        unqualified.push(UnqualifiedImport {
                            module: index,
                            selected: None,
                        });
                        continue;
                    }
                }
                for (index, module) in modules.iter().enumerate() {
                    if !module.api.is_dependency
                        && !module.api.is_package
                        && module.api.file_module_path.len() == path.len() + 1
                        && module.api.file_module_path[..path.len()] == path[..]
                    {
                        if !imported_modules.contains(&index) {
                            imported_modules.push(index);
                        }
                        unqualified.push(UnqualifiedImport {
                            module: index,
                            selected: None,
                        });
                    }
                }
                continue;
            }
            let Some((index, consumed)) = find_fallback_module(modules, path, mode) else {
                continue;
            };
            if !imported_modules.contains(&index) {
                imported_modules.push(index);
            }
            if consumed == path.len() {
                if let Some(alias) = &entry.alias {
                    imports.insert(alias.clone(), index);
                } else {
                    if path.len() == 1 {
                        imports.entry(path[0].clone()).or_insert(index);
                    }
                    unqualified.push(UnqualifiedImport {
                        module: index,
                        selected: None,
                    });
                }
            } else if consumed + 1 == path.len() && entry.alias.is_none() {
                unqualified.push(UnqualifiedImport {
                    module: index,
                    selected: Some(path[consumed].clone()),
                });
            }
        }
    }
}

fn collect_comments(source: &str, tokens: &[Token]) -> Vec<Comment> {
    let mut comments = Vec::new();
    let mut previous_end = 0;
    for token in tokens {
        scan_comments(source, previous_end, token.span.start, &mut comments);
        previous_end = token.span.end;
    }
    scan_comments(source, previous_end, source.len(), &mut comments);
    comments
}

fn scan_comments(source: &str, start: usize, end: usize, out: &mut Vec<Comment>) {
    if start >= end || end > source.len() {
        return;
    }
    let bytes = source.as_bytes();
    let mut index = start;
    while index < end {
        if bytes[index] == b'/' && index + 1 < end && bytes[index + 1] == b'/' {
            let mut line_end = index + 2;
            while line_end < end && bytes[line_end] != b'\n' {
                line_end += 1;
            }
            let text = &source[index..line_end];
            out.push(Comment {
                span: Span::new(index, line_end),
                doc: text.starts_with("///") || text.starts_with("//!"),
            });
            index = line_end;
            continue;
        }
        if bytes[index] == b'/' && index + 1 < end && bytes[index + 1] == b'*' {
            let comment_start = index;
            let mut depth = 1;
            let mut cursor = index + 2;
            while cursor < end && depth > 0 {
                if bytes[cursor] == b'/' && cursor + 1 < end && bytes[cursor + 1] == b'*' {
                    depth += 1;
                    cursor += 2;
                } else if bytes[cursor] == b'*' && cursor + 1 < end && bytes[cursor + 1] == b'/' {
                    depth -= 1;
                    cursor += 2;
                } else {
                    cursor += 1;
                }
            }
            let text = &source[comment_start..cursor];
            out.push(Comment {
                span: Span::new(comment_start, cursor),
                doc: text.starts_with("/**") && !text.starts_with("/**/"),
            });
            index = cursor;
            continue;
        }
        index += 1;
    }
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

pub fn diagnostics(document: &Document) -> Json {
    let mut items = Vec::new();
    for diagnostic in document
        .analysis
        .diagnostics
        .iter()
        .chain(document.extra_diagnostics.iter())
    {
        let mut end = diagnostic.span.end.min(document.source.len());
        if end <= diagnostic.span.start {
            end = next_char_boundary(&document.source, end);
        }
        let mut message = diagnostic.message.clone();
        for note in &diagnostic.notes {
            message.push_str("\nnote: ");
            message.push_str(note);
        }
        if let Some(help) = &diagnostic.help {
            message.push_str("\nhelp: ");
            message.push_str(help);
        }
        items.push(Json::object(vec![
            (
                "range",
                document.range(Span::new(diagnostic.span.start, end)),
            ),
            (
                "severity",
                Json::Int(match diagnostic.severity {
                    Severity::Error => 1,
                    Severity::Warning => 2,
                }),
            ),
            ("code", Json::text(diagnostic.code)),
            ("source", Json::text("morrow")),
            ("message", Json::text(message)),
        ]));
    }
    Json::Array(items)
}

fn next_char_boundary(source: &str, offset: usize) -> usize {
    if offset >= source.len() {
        return source.len();
    }
    offset + source[offset..].chars().next().map_or(0, char::len_utf8)
}

pub fn diagnostics_publish(document: &Document) -> Json {
    Json::object(vec![
        ("uri", Json::text(document.uri.clone())),
        ("diagnostics", diagnostics(document)),
    ])
}

// ---------------------------------------------------------------------------
// Completion
// ---------------------------------------------------------------------------

pub fn completion(document: &Document, offset: usize) -> Json {
    if document.is_literal_or_comment(offset) {
        return Json::Array(Vec::new());
    }
    let before = &document.source[..offset.min(document.source.len())];
    let trimmed = before.trim_end();
    let mut items = Vec::new();

    if trimmed.ends_with('.') {
        let dot = trimmed.len() - 1;
        if let Some((module_index, rest)) = document.qualified_before(dot) {
            push_module_members(document, module_index, &rest, &mut items);
            return Json::Array(items);
        }
        if let Some(type_name) = document.receiver_type(dot) {
            push_method_items(document, &type_name, &mut items);
            return Json::Array(items);
        }
        if let Some(prefix) = document.dotted_name_before(dot) {
            if push_builtin_path_members(&prefix, None, &mut items) {
                return Json::Array(items);
            }
        }
        let before = document.source[..dot].trim_end();
        let left = &before[before
            .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .map(|index| index + 1)
            .unwrap_or(0)..];
        if !left.is_empty() && push_unqualified_type_members(document, left, &mut items) {
            return Json::Array(items);
        }
        return Json::Array(items);
    }

    let partial_start = trimmed
        .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .map(|index| index + 1)
        .unwrap_or(0);
    let partial = &trimmed[partial_start..];
    let prefix_part = trimmed[..partial_start].trim_end();
    if !partial.is_empty() && prefix_part.ends_with('.') {
        let dot = prefix_part.len() - 1;
        if let Some(prefix) = document.dotted_name_before(dot) {
            if push_builtin_path_members(&prefix, Some(partial), &mut items) {
                return Json::Array(items);
            }
        }
    }

    if trimmed.ends_with('@') {
        for (name, doc) in builtins::ATTRIBUTES {
            items.push(Json::object(vec![
                ("label", Json::text(*name)),
                ("kind", Json::Int(15)),
                ("detail", Json::text(format!("@{name}(...)"))),
                ("documentation", markdown(doc)),
            ]));
        }
        return Json::Array(items);
    }

    for symbol in document.symbols.visible_locals(offset) {
        items.push(Json::object(vec![
            ("label", Json::text(symbol.name.clone())),
            ("kind", Json::Int(6)),
            ("detail", Json::text(symbol.detail.clone())),
        ]));
    }

    for symbol in document.symbols.top_level() {
        let (kind, insert, format) = match symbol.kind {
            SymbolKind::Function => {
                let snippet = function_snippet(document, &symbol.name);
                (3, snippet, 2)
            }
            SymbolKind::Type => (22, symbol.name.clone(), 1),
            SymbolKind::Enum => (13, symbol.name.clone(), 1),
            SymbolKind::Constant => (21, symbol.name.clone(), 1),
            SymbolKind::Module => (9, symbol.name.clone(), 1),
            _ => (1, symbol.name.clone(), 1),
        };
        let detail = if symbol.visibility == morrow_syntax::Visibility::Public
            && !symbol.detail.starts_with("pub ")
        {
            format!("pub {}", symbol.detail)
        } else {
            symbol.detail.clone()
        };
        let mut fields = vec![
            ("label", Json::text(symbol.name.clone())),
            ("kind", Json::Int(kind)),
            ("detail", Json::text(detail)),
            ("insertText", Json::text(insert)),
            ("insertTextFormat", Json::Int(format)),
            ("filterText", Json::text(symbol.name.clone())),
        ];
        if let Some(doc) = &symbol.doc {
            fields.push(("documentation", markdown(doc)));
        }
        items.push(Json::object(fields));
    }

    for symbol in &document.symbols.items {
        if symbol.kind == SymbolKind::Variant {
            let label = symbol.detail.clone();
            let mut fields = vec![
                ("label", Json::text(label.clone())),
                ("kind", Json::Int(20)),
                (
                    "detail",
                    Json::text(format!(
                        "{} variant",
                        symbol.container.clone().unwrap_or_default()
                    )),
                ),
                ("insertText", Json::text(symbol.name.clone())),
                ("filterText", Json::text(label)),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
    }

    // Public names from explicit imports and project-wide discovery.
    let local_names: HashSet<String> = document
        .symbols
        .top_level()
        .map(|symbol| symbol.name.clone())
        .collect();
    let explicit_names: HashSet<String> = document
        .unqualified
        .iter()
        .filter_map(|entry| entry.selected.clone())
        .collect();
    let mut unqualified_modules: Vec<(usize, Option<String>)> = document
        .unqualified
        .iter()
        .map(|entry| (entry.module, entry.selected.clone()))
        .collect();
    for &module_index in &document.project_wide {
        if !unqualified_modules
            .iter()
            .any(|(index, selected)| *index == module_index && selected.is_none())
        {
            unqualified_modules.push((module_index, None));
        }
    }
    let mut emitted: HashSet<String> = HashSet::new();
    for (module_index, selected) in unqualified_modules {
        let Some(module) = document.modules.get(module_index) else {
            continue;
        };
        let is_discovery = document.project_wide.contains(&module_index);
        for symbol in module.symbols.top_level() {
            if let Some(selected_name) = &selected {
                if symbol.name != *selected_name {
                    continue;
                }
            }
            if !document.module_visible(module_index, symbol) {
                continue;
            }
            if selected.is_none()
                && (local_names.contains(&symbol.name) || explicit_names.contains(&symbol.name))
            {
                continue;
            }
            if is_discovery
                && document.unqualified.iter().any(|entry| {
                    entry.module == module_index
                        && entry.selected.is_some()
                        && entry.selected.as_deref() == Some(symbol.name.as_str())
                })
            {
                continue;
            }
            if !selected.is_some() && !emitted.insert(symbol.name.clone()) {
                continue;
            }
            push_external_completion(symbol, &mut items);
        }
        for symbol in &module.symbols.items {
            if symbol.kind != SymbolKind::Variant {
                continue;
            }
            let container_visible = symbol.container.as_deref().is_some_and(|container| {
                selected
                    .as_deref()
                    .is_none_or(|selected| selected == container)
                    && module.symbols.items.iter().any(|candidate| {
                        candidate.name == container
                            && matches!(candidate.kind, SymbolKind::Type | SymbolKind::Enum)
                            && document.module_visible(module_index, candidate)
                    })
            });
            if container_visible {
                push_external_variant(symbol, &mut items);
            }
        }
    }
    let mut seen_aliases = HashSet::new();
    for (alias, module_index) in &document.imports {
        if alias.contains('.') {
            continue;
        }
        if !seen_aliases.insert(alias.clone()) {
            continue;
        }
        let Some(module) = document.modules.get(*module_index) else {
            continue;
        };
        items.push(Json::object(vec![
            ("label", Json::text(alias.clone())),
            ("kind", Json::Int(9)),
            ("detail", Json::text(format!("module {}", module.primary))),
            ("insertText", Json::text(alias.clone())),
        ]));
    }

    for function in builtins::PREDECLARED {
        items.push(Json::object(vec![
            ("label", Json::text(function.name)),
            ("kind", Json::Int(3)),
            ("detail", Json::text(function.signature)),
            (
                "insertText",
                Json::text(format!(
                    "{}({})",
                    function.name,
                    function_params(function.signature)
                )),
            ),
            ("insertTextFormat", Json::Int(2)),
            ("documentation", markdown(function.doc)),
        ]));
    }

    for function in builtins::PATH_FUNCTIONS {
        if function.name.contains('.') {
            continue;
        }
        items.push(Json::object(vec![
            ("label", Json::text(function.name)),
            ("kind", Json::Int(3)),
            ("detail", Json::text(function.signature)),
            ("documentation", markdown(function.doc)),
        ]));
    }

    for (name, doc) in builtins::TYPES {
        let plain = name
            .split('<')
            .next()
            .unwrap_or(name)
            .split('{')
            .next()
            .unwrap_or(name)
            .trim();
        items.push(Json::object(vec![
            ("label", Json::text(*name)),
            ("kind", Json::Int(22)),
            ("detail", Json::text("built-in type")),
            ("insertText", Json::text(plain.to_string())),
            ("filterText", Json::text(plain.to_string())),
            ("documentation", markdown(doc)),
        ]));
    }

    for keyword in builtins::KEYWORDS {
        items.push(Json::object(vec![
            ("label", Json::text(*keyword)),
            ("kind", Json::Int(14)),
            (
                "detail",
                Json::text(keyword_doc(keyword).unwrap_or("keyword")),
            ),
        ]));
    }

    for (label, snippet) in SNIPPETS {
        items.push(Json::object(vec![
            ("label", Json::text(*label)),
            ("kind", Json::Int(15)),
            ("detail", Json::text("snippet")),
            ("insertText", Json::text(*snippet)),
            ("insertTextFormat", Json::Int(2)),
        ]));
    }

    Json::Array(items)
}

fn push_method_items(document: &Document, type_name: &str, items: &mut Vec<Json>) {
    for symbol in document.symbols.methods_for_type(type_name) {
        let mut fields = vec![
            ("label", Json::text(symbol.name.clone())),
            ("kind", Json::Int(2)),
            ("detail", Json::text(symbol.detail.clone())),
        ];
        if let Some(doc) = &symbol.doc {
            fields.push(("documentation", markdown(doc)));
        }
        items.push(Json::object(fields));
    }
    for method in builtins::builtin_methods(type_name)
        .iter()
        .chain(builtins::extra_builtin_methods(type_name).iter())
    {
        items.push(Json::object(vec![
            ("label", Json::text(method.name)),
            ("kind", Json::Int(2)),
            ("detail", Json::text(method.signature)),
            ("documentation", markdown(method.doc)),
        ]));
    }
    let prefix = format!("{type_name}.");
    for function in builtins::PATH_FUNCTIONS {
        let Some(name) = function.name.strip_prefix(&prefix) else {
            continue;
        };
        items.push(Json::object(vec![
            ("label", Json::text(name)),
            ("kind", Json::Int(3)),
            ("detail", Json::text(function.signature)),
            ("documentation", markdown(function.doc)),
        ]));
    }
    if builtins::builtin_method(type_name, "clone").is_some()
        && !builtins::builtin_methods(type_name)
            .iter()
            .any(|m| m.name == "clone")
    {
        let clone = &builtins::CLONE;
        items.push(Json::object(vec![
            ("label", Json::text(clone.name)),
            ("kind", Json::Int(2)),
            ("detail", Json::text(clone.signature)),
            ("documentation", markdown(clone.doc)),
        ]));
    }
    for field in &document.symbols.items {
        if field.kind == SymbolKind::Field && field.container.as_deref() == Some(type_name) {
            items.push(Json::object(vec![
                ("label", Json::text(field.name.clone())),
                ("kind", Json::Int(5)),
                ("detail", Json::text(field.detail.clone())),
            ]));
        }
    }
    for (module_index, module) in document.modules.iter().enumerate() {
        for symbol in module.symbols.methods_for_type(type_name) {
            if !document.module_visible(module_index, symbol) {
                continue;
            }
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(2)),
                ("detail", Json::text(symbol.detail.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        for symbol in &module.symbols.items {
            if symbol.kind == SymbolKind::Field
                && symbol.container.as_deref() == Some(type_name)
                && document.module_visible(module_index, symbol)
            {
                let mut fields = vec![
                    ("label", Json::text(symbol.name.clone())),
                    ("kind", Json::Int(5)),
                    ("detail", Json::text(symbol.detail.clone())),
                ];
                if let Some(doc) = &symbol.doc {
                    fields.push(("documentation", markdown(doc)));
                }
                items.push(Json::object(fields));
            }
        }
    }
}

fn function_snippet(document: &Document, name: &str) -> String {
    let Some(function) = document.function_decl(name) else {
        return format!("{name}()");
    };
    let params = function
        .params
        .iter()
        .filter(|param| param.name != "self")
        .enumerate()
        .map(|(index, param)| format!("${{{}:{}}}", index + 1, param.name))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{name}({params})")
}

fn function_params(signature: &str) -> String {
    let Some(open) = signature.find('(') else {
        return String::new();
    };
    let Some(close) = signature.rfind(')') else {
        return String::new();
    };
    let inner = &signature[open + 1..close];
    if inner.trim().is_empty() {
        return String::new();
    }
    let mut depth = 0;
    let mut parts = Vec::new();
    let mut current = String::new();
    for ch in inner.chars() {
        match ch {
            '<' | '(' | '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            '>' | ')' | ']' | '}' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    parts.push(current.trim().to_string());
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let name = part
                .split(':')
                .next()
                .unwrap_or(part)
                .trim()
                .trim_start_matches("...");
            format!("${{{}:{}}}", index + 1, name)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

const SNIPPETS: &[(&str, &str)] = &[
    ("main", "fn main() {\n\t$0\n}"),
    (
        "fn",
        "fn ${1:name}(${2:value}: ${3:Int}) -> ${4:Int} {\n\t$0\n}",
    ),
    ("let", "let ${1:name} = ${2:value}"),
    ("var", "var ${1:name}: ${2:Int} = ${3:0}"),
    ("if", "if ${1:condition} {\n\t$0\n}"),
    ("if let", "if let ${1:pattern} = ${2:value} {\n\t$0\n}"),
    (
        "match",
        "match ${1:value} {\n\t${2:.Some} => ${3:result}\n\t${4:_} => ${5:other}\n}",
    ),
    ("for", "for ${1:item} in ${2:items} {\n\t$0\n}"),
    ("while", "while ${1:condition} {\n\t$0\n}"),
    ("type", "type ${1:Name} = {\n\t${2:field}: ${3:Text}\n}"),
    ("enum", "enum ${1:Name} {\n\t${2:Variant}\n}"),
    (
        "extend",
        "extend ${1:Type} {\n\tfn ${2:method}(self: view ${1:Type}) -> ${3:Unit} {\n\t\t$0\n\t}\n}",
    ),
    (
        "test",
        "@test\nfn ${1:name}() {\n\tassert(${2:condition}, \"${3:message}\")\n}",
    ),
    (
        "doc",
        "/// ${1:Description.}\n/// @param {${2:Int}} ${3:value} - ${4:What it means.}\n",
    ),
    ("defer", "defer {\n\t$0\n}"),
    (
        "throws",
        "fn ${1:name}(${2:value}: ${3:Text}) throws ${4:Error} {\n\t$0\n}",
    ),
];

// ---------------------------------------------------------------------------
// Hover
// ---------------------------------------------------------------------------

pub fn hover(document: &Document, offset: usize) -> Json {
    let Some((word, span)) = document.word_at(offset) else {
        return Json::Null;
    };
    let mut previous = span.start;
    while previous > 0 && document.source.as_bytes()[previous - 1].is_ascii_whitespace() {
        previous -= 1;
    }
    if previous > 0 && document.source.as_bytes()[previous - 1] == b'.' {
        let dot = previous - 1;
        if let Some((module_index, rest)) = document.qualified_before(dot) {
            let symbol = if rest.is_empty() {
                document.module_symbol(module_index, word)
            } else if rest.len() == 1 {
                document
                    .module_variant(module_index, &rest[0], word)
                    .or_else(|| document.module_symbol(module_index, word))
            } else {
                None
            };
            if let Some(symbol) = symbol {
                return hover_external_symbol(document, symbol, span);
            }
            return Json::Null;
        }
        if let Some(prefix) = document.dotted_name_before(dot) {
            if let Some(function) = builtins::path_function(&format!("{prefix}.{word}")) {
                return hover_markdown(function.signature, function.doc, span, document);
            }
        }
        if let Some(type_name) = document.receiver_type(dot) {
            if let Some(method) = document.symbols.resolve(word, offset, Some(&type_name)) {
                return hover_symbol(document, method, span);
            }
            if let Some(method) = document
                .modules
                .iter()
                .enumerate()
                .find_map(|(index, module)| {
                    module.symbols.items.iter().find(|symbol| {
                        symbol.kind == SymbolKind::Method
                            && symbol.name == word
                            && symbol.container.as_deref() == Some(type_name.as_str())
                            && document.module_visible(index, symbol)
                    })
                })
            {
                return hover_external_symbol(document, method, span);
            }
            if let Some(method) = builtins::builtin_method(&type_name, word) {
                return hover_markdown(&method.signature, method.doc, span, document);
            }
            if let Some(function) = builtins::path_function(&format!("{type_name}.{word}")) {
                return hover_markdown(function.signature, function.doc, span, document);
            }
            if let Some(field) = document.symbols.items.iter().find(|symbol| {
                symbol.kind == SymbolKind::Field
                    && symbol.name == word
                    && symbol.container.as_deref() == Some(type_name.as_str())
            }) {
                return hover_symbol(document, field, span);
            }
            if let Some(field) = document.modules.iter().find_map(|module| {
                module.symbols.items.iter().find(|symbol| {
                    symbol.kind == SymbolKind::Field
                        && symbol.name == word
                        && symbol.container.as_deref() == Some(type_name.as_str())
                })
            }) {
                return hover_external_symbol(document, field, span);
            }
        }
        let left = document.source[..dot].trim_end();
        let left = &left[left
            .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .map(|index| index + 1)
            .unwrap_or(0)..];
        if !left.is_empty() {
            if let Some(member) = document.unqualified_member(left, word) {
                return hover_external_symbol(document, member, span);
            }
        }
    }
    if let Some(symbol) = document.symbols.resolve(word, offset, None) {
        return hover_symbol(document, symbol, span);
    }
    for module_index in document.unqualified_indices() {
        if !document.exposes_unqualified(module_index, word) {
            continue;
        }
        if let Some(symbol) = document.module_symbol(module_index, word) {
            return hover_external_symbol(document, symbol, span);
        }
    }
    if let Some(function) = builtins::predeclared(word) {
        return hover_markdown(function.signature, function.doc, span, document);
    }
    if let Some(function) = builtins::path_function(word) {
        return hover_markdown(function.signature, function.doc, span, document);
    }
    if let Some(doc) = builtins::type_doc(word) {
        return hover_markdown(&format!("type {word}"), doc, span, document);
    }
    if let Some(doc) = keyword_doc(word) {
        return hover_markdown(word, doc, span, document);
    }
    Json::Null
}

fn hover_symbol(document: &Document, symbol: &crate::symbols::Symbol, span: Span) -> Json {
    let mut text = format!("```morrow\n{}\n```", symbol.detail);
    if symbol.kind == SymbolKind::Variable || symbol.kind == SymbolKind::Parameter {
        text = format!(
            "```morrow\n{}: {}\n```",
            symbol.name,
            symbol
                .ty
                .as_ref()
                .map(|ty| ty.to_string())
                .unwrap_or_else(|| "?".to_string())
        );
    }
    if let Some(doc) = &symbol.doc {
        text.push_str("\n\n");
        text.push_str(doc);
    }
    Json::object(vec![
        ("contents", markdown(&text)),
        ("range", document.range(span)),
    ])
}

fn push_unqualified_type_members(
    document: &Document,
    container: &str,
    items: &mut Vec<Json>,
) -> bool {
    let mut matched = false;
    for module_index in document.unqualified_indices() {
        let Some(module) = document.modules.get(module_index) else {
            continue;
        };
        if !document.exposes_unqualified(module_index, container) {
            continue;
        }
        if !module.symbols.items.iter().any(|symbol| {
            symbol.name == container
                && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Enum)
                && document.module_visible(module_index, symbol)
        }) {
            continue;
        }
        for symbol in &module.symbols.items {
            if symbol.container.as_deref() != Some(container) {
                continue;
            }
            match symbol.kind {
                SymbolKind::Variant => {
                    matched = true;
                    let mut fields = vec![
                        ("label", Json::text(symbol.name.clone())),
                        ("kind", Json::Int(20)),
                        ("detail", Json::text(format!("{container} variant"))),
                        ("insertText", Json::text(symbol.name.clone())),
                        ("filterText", Json::text(symbol.name.clone())),
                    ];
                    if let Some(doc) = &symbol.doc {
                        fields.push(("documentation", markdown(doc)));
                    }
                    items.push(Json::object(fields));
                }
                SymbolKind::Field => {
                    matched = true;
                    let mut fields = vec![
                        ("label", Json::text(symbol.name.clone())),
                        ("kind", Json::Int(5)),
                        ("detail", Json::text(symbol.detail.clone())),
                    ];
                    if let Some(doc) = &symbol.doc {
                        fields.push(("documentation", markdown(doc)));
                    }
                    items.push(Json::object(fields));
                }
                _ => {}
            }
        }
    }
    matched
}

fn hover_external_symbol(document: &Document, symbol: &crate::symbols::Symbol, span: Span) -> Json {
    let mut text = format!("```morrow\n{}\n```", symbol.detail);
    if let Some(doc) = &symbol.doc {
        text.push_str("\n\n");
        text.push_str(doc);
    }
    Json::object(vec![
        ("contents", markdown(&text)),
        ("range", document.range(span)),
    ])
}

fn module_function_snippet(symbol: &crate::symbols::Symbol) -> String {
    format!("{}({})", symbol.name, function_params(&symbol.detail))
}

fn push_external_completion(symbol: &crate::symbols::Symbol, items: &mut Vec<Json>) {
    match symbol.kind {
        SymbolKind::Function => {
            let snippet = module_function_snippet(symbol);
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(3)),
                ("detail", Json::text(symbol.detail.clone())),
                ("insertText", Json::text(snippet)),
                ("insertTextFormat", Json::Int(2)),
                ("filterText", Json::text(symbol.name.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Type => {
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(22)),
                ("detail", Json::text(symbol.detail.clone())),
                ("insertText", Json::text(symbol.name.clone())),
                ("filterText", Json::text(symbol.name.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Enum => {
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(13)),
                ("detail", Json::text(symbol.detail.clone())),
                ("insertText", Json::text(symbol.name.clone())),
                ("filterText", Json::text(symbol.name.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Constant => {
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(21)),
                ("detail", Json::text(symbol.detail.clone())),
                ("insertText", Json::text(symbol.name.clone())),
                ("filterText", Json::text(symbol.name.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Method => {
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(2)),
                ("detail", Json::text(symbol.detail.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Field => {
            let mut fields = vec![
                ("label", Json::text(symbol.name.clone())),
                ("kind", Json::Int(5)),
                ("detail", Json::text(symbol.detail.clone())),
            ];
            if let Some(doc) = &symbol.doc {
                fields.push(("documentation", markdown(doc)));
            }
            items.push(Json::object(fields));
        }
        SymbolKind::Variant => push_external_variant(symbol, items),
        _ => {}
    }
}

fn push_external_variant(symbol: &crate::symbols::Symbol, items: &mut Vec<Json>) {
    let label = symbol.detail.clone();
    let mut fields = vec![
        ("label", Json::text(label.clone())),
        ("kind", Json::Int(20)),
        (
            "detail",
            Json::text(format!(
                "{} variant",
                symbol.container.clone().unwrap_or_default()
            )),
        ),
        ("insertText", Json::text(symbol.name.clone())),
        ("filterText", Json::text(label)),
    ];
    if let Some(doc) = &symbol.doc {
        fields.push(("documentation", markdown(doc)));
    }
    items.push(Json::object(fields));
}

fn push_builtin_path_members(prefix: &str, filter: Option<&str>, items: &mut Vec<Json>) -> bool {
    let dot_prefix = format!("{prefix}.");
    let mut found = false;
    let mut modules = Vec::new();
    let mut seen_modules = HashSet::new();
    for function in builtins::PATH_FUNCTIONS {
        let Some(rest) = function.name.strip_prefix(&dot_prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((module, _)) = rest.split_once('.') {
            if filter.is_none_or(|filter| module.starts_with(filter)) && seen_modules.insert(module)
            {
                modules.push(module);
            }
            continue;
        }
        if filter.is_some_and(|filter| !rest.starts_with(filter)) {
            continue;
        }
        found = true;
        items.push(Json::object(vec![
            ("label", Json::text(rest)),
            ("kind", Json::Int(3)),
            ("detail", Json::text(function.signature)),
            ("documentation", markdown(function.doc)),
        ]));
    }
    for module in modules {
        found = true;
        items.push(Json::object(vec![
            ("label", Json::text(module)),
            ("kind", Json::Int(9)),
            (
                "detail",
                Json::text(format!("builtin module {prefix}.{module}")),
            ),
        ]));
    }
    found
}

fn push_module_members(
    document: &Document,
    module_index: usize,
    rest: &[String],
    items: &mut Vec<Json>,
) {
    let Some(module) = document.modules.get(module_index) else {
        return;
    };
    if rest.is_empty() {
        for symbol in module.symbols.top_level() {
            if !document.module_visible(module_index, symbol) {
                continue;
            }
            push_external_completion(symbol, items);
        }
        return;
    }
    if rest.len() == 1 {
        let container = &rest[0];
        for symbol in &module.symbols.items {
            if symbol.container.as_deref() != Some(container.as_str()) {
                continue;
            }
            match symbol.kind {
                SymbolKind::Variant => {
                    let mut fields = vec![
                        ("label", Json::text(symbol.name.clone())),
                        ("kind", Json::Int(20)),
                        ("detail", Json::text(format!("{container} variant"))),
                        ("insertText", Json::text(symbol.name.clone())),
                        ("filterText", Json::text(symbol.name.clone())),
                    ];
                    if let Some(doc) = &symbol.doc {
                        fields.push(("documentation", markdown(doc)));
                    }
                    items.push(Json::object(fields));
                }
                SymbolKind::Field => {
                    let mut fields = vec![
                        ("label", Json::text(symbol.name.clone())),
                        ("kind", Json::Int(5)),
                        ("detail", Json::text(symbol.detail.clone())),
                    ];
                    if let Some(doc) = &symbol.doc {
                        fields.push(("documentation", markdown(doc)));
                    }
                    items.push(Json::object(fields));
                }
                _ => {}
            }
        }
    }
}

fn hover_markdown(signature: &str, doc: &str, span: Span, document: &Document) -> Json {
    Json::object(vec![
        (
            "contents",
            markdown(&format!("```morrow\n{signature}\n```\n\n{doc}")),
        ),
        ("range", document.range(span)),
    ])
}

fn markdown(text: &str) -> Json {
    Json::object(vec![
        ("kind", Json::text("markdown")),
        ("value", Json::text(text)),
    ])
}

fn keyword_doc(keyword: &str) -> Option<&'static str> {
    Some(match keyword {
        "fn" => "Declare a function. Every parameter needs a type.",
        "let" => "Bind a value immutably. Rebinding a `let` is an error.",
        "var" => "Bind a mutable value.",
        "type" => "Declare a product type, a `distinct` newtype, or an alias.",
        "enum" => "Declare a sum type. `match` on it must be exhaustive.",
        "extend" => "Add methods to a type, or declare trait conformance.",
        "match" => "Match a value against patterns. Every case must be covered.",
        "throws" => "Declare the errors a function can raise.",
        "catch" => "Handle a raised error or an `Err` result.",
        "defer" => "Run a block when the current scope exits, in reverse order.",
        "mut" => "Write view, or a write receiver. `mut` is a type, not a binding.",
        "view" => "Read-only view. The default way to pass a value without copying.",
        "pub" => "Export a declaration from its module.",
        "unsafe" => "Allow the unsafe operations. Every block needs a `// SAFETY:` comment.",
        "comptime" => "Evaluate at compile time.",
        "requires" | "ensures" => "A contract that runs at the function boundary.",
        "use" => "Import names from another module.",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Signature help
// ---------------------------------------------------------------------------

pub fn signature_help(document: &Document, offset: usize) -> Json {
    if document.in_interpolation(offset) {
        return signature_help_in_text(document, offset);
    }
    let Some(open) = open_call(document, offset) else {
        return Json::Null;
    };
    let tokens = &document.tokens;
    if open == 0 {
        return Json::Null;
    }
    let callee = &tokens[open - 1];
    let TokenKind::Ident(name) = &callee.kind else {
        return Json::Null;
    };
    let mut signatures = Vec::new();
    let mut is_method = false;

    let mut dot_token = None;
    if open >= 2 && tokens[open - 2].same_punct(Punct::Dot) {
        is_method = true;
        dot_token = Some(tokens[open - 2].span.start);
    }

    if let Some(dot) = dot_token {
        if let Some((module_index, rest)) = document.qualified_before(dot) {
            if rest.is_empty() {
                if let Some(symbol) = document.module_symbol(module_index, name) {
                    if symbol.kind == SymbolKind::Function {
                        signatures.push(signature_json(
                            &symbol.detail,
                            &params_of_detail(&symbol.detail),
                            symbol.doc.as_deref(),
                        ));
                    }
                }
            } else if rest.len() == 1 {
                if let Some(symbol) = document.module_variant(module_index, &rest[0], name) {
                    signatures.push(signature_json(
                        &symbol.detail,
                        &params_of_detail(&symbol.detail),
                        symbol.doc.as_deref(),
                    ));
                }
            }
        }
        if signatures.is_empty() {
            if let Some(prefix) = document.dotted_name_before(dot) {
                if let Some(function) = builtins::path_function(&format!("{prefix}.{name}")) {
                    signatures.push(signature_json(
                        function.signature,
                        &params_of_detail(function.signature),
                        Some(function.doc),
                    ));
                }
            }
        }
        if signatures.is_empty() {
            if let Some(type_name) = document.receiver_type(dot) {
                if let Some(function) = document
                    .symbols
                    .methods_for_type(&type_name)
                    .into_iter()
                    .find(|symbol| symbol.name == *name)
                {
                    signatures.push(signature_json(
                        &signature_label(function),
                        &params_of_detail(&function.detail),
                        None,
                    ));
                } else if let Some(method) = builtins::builtin_method(&type_name, name) {
                    signatures.push(signature_json(
                        method.signature,
                        &params_of_detail(method.signature),
                        Some(method.doc),
                    ));
                } else if let Some(function) =
                    builtins::path_function(&format!("{type_name}.{name}"))
                {
                    signatures.push(signature_json(
                        function.signature,
                        &params_of_detail(function.signature),
                        Some(function.doc),
                    ));
                } else if let Some(symbol) =
                    document
                        .modules
                        .iter()
                        .enumerate()
                        .find_map(|(index, module)| {
                            module
                                .symbols
                                .methods_for_type(&type_name)
                                .into_iter()
                                .find(|symbol| {
                                    symbol.name == *name && document.module_visible(index, symbol)
                                })
                        })
                {
                    signatures.push(signature_json(
                        &symbol.detail,
                        &params_of_detail(&symbol.detail),
                        symbol.doc.as_deref(),
                    ));
                }
            }
        }
    } else if let Some(function) = document.function_decl(name) {
        signatures.push(signature_json(
            &signature_label_for_decl(function),
            &function
                .params
                .iter()
                .filter(|param| param.name != "self")
                .map(|param| format!("{}: {}", param.name, type_text(&param.ty)))
                .collect::<Vec<_>>(),
            None,
        ));
    } else if let Some(symbol) = document
        .unqualified_indices()
        .into_iter()
        .find_map(|index| {
            if !document.exposes_unqualified(index, name) {
                return None;
            }
            document.modules.get(index).and_then(|module| {
                module.symbols.items.iter().find(|symbol| {
                    symbol.kind == SymbolKind::Function
                        && symbol.name == *name
                        && document.module_visible(index, symbol)
                })
            })
        })
    {
        signatures.push(signature_json(
            &symbol.detail,
            &params_of_detail(&symbol.detail),
            symbol.doc.as_deref(),
        ));
    } else if let Some(function) = builtins::predeclared(name) {
        signatures.push(signature_json(
            function.signature,
            &params_of_detail(function.signature),
            Some(function.doc),
        ));
    }

    if signatures.is_empty() {
        return Json::Null;
    }
    let _ = is_method;
    let active = active_parameter(document, open, offset);
    Json::object(vec![
        ("signatures", Json::Array(signatures)),
        ("activeSignature", Json::Int(0)),
        ("activeParameter", Json::Int(active as i64)),
    ])
}

/// Signature help for a call inside `{...}` in a string. The lexer emits the
/// whole string as one token, so this scans the source instead.
fn signature_help_in_text(document: &Document, offset: usize) -> Json {
    let before = &document.source[..offset.min(document.source.len())];
    let mut depth = 0i64;
    let mut open = None;
    for (index, ch) in before.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    open = Some(index);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let Some(open) = open else {
        return Json::Null;
    };
    let mut end = open;
    while end > 0 {
        let Some(ch) = before[..end].chars().next_back() else {
            break;
        };
        if !ch.is_whitespace() {
            break;
        }
        end -= ch.len_utf8();
    }
    let mut start = end;
    while start > 0 {
        let Some(ch) = before[..start].chars().next_back() else {
            break;
        };
        if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        start -= ch.len_utf8();
    }
    if start == end {
        return Json::Null;
    }
    let name = &before[start..end];
    let mut dot = start;
    while dot > 0 {
        let Some(ch) = before[..dot].chars().next_back() else {
            break;
        };
        if !ch.is_whitespace() {
            break;
        }
        dot -= ch.len_utf8();
    }
    let signatures = if dot > 0 && before[..dot].ends_with('.') {
        let dot = dot - 1;
        let Some(type_name) = document.receiver_type(dot) else {
            return Json::Null;
        };
        if let Some(function) = document
            .symbols
            .methods_for_type(&type_name)
            .into_iter()
            .find(|symbol| symbol.name == name)
        {
            vec![signature_json(
                &signature_label(function),
                &params_of_detail(&function.detail),
                None,
            )]
        } else if let Some(method) = builtins::builtin_method(&type_name, name) {
            vec![signature_json(
                method.signature,
                &params_of_detail(method.signature),
                Some(method.doc),
            )]
        } else if let Some(function) = builtins::path_function(&format!("{type_name}.{name}")) {
            vec![signature_json(
                function.signature,
                &params_of_detail(function.signature),
                Some(function.doc),
            )]
        } else {
            Vec::new()
        }
    } else if let Some(function) = document.function_decl(name) {
        vec![signature_json(
            &signature_label_for_decl(function),
            &function
                .params
                .iter()
                .filter(|param| param.name != "self")
                .map(|param| format!("{}: {}", param.name, type_text(&param.ty)))
                .collect::<Vec<_>>(),
            None,
        )]
    } else if let Some(function) = builtins::predeclared(name) {
        vec![signature_json(
            function.signature,
            &params_of_detail(function.signature),
            Some(function.doc),
        )]
    } else {
        Vec::new()
    };
    if signatures.is_empty() {
        return Json::Null;
    }
    Json::object(vec![
        ("signatures", Json::Array(signatures)),
        ("activeSignature", Json::Int(0)),
        (
            "activeParameter",
            Json::Int(active_parameter_in_text(before, open) as i64),
        ),
    ])
}

fn active_parameter_in_text(before: &str, open: usize) -> usize {
    let mut depth = 0i64;
    let mut count = 0;
    for ch in before[open + 1..].chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

fn open_call(document: &Document, offset: usize) -> Option<usize> {
    let tokens = &document.tokens;
    let start = tokens
        .iter()
        .position(|token| token.span.start >= offset)
        .unwrap_or(tokens.len());
    let mut depth = 0i64;
    for index in (0..start).rev() {
        let token = &tokens[index];
        if token.span.end > offset {
            continue;
        }
        match token.kind {
            TokenKind::Punct(Punct::RParen) => depth += 1,
            TokenKind::Punct(Punct::LParen) => {
                if depth == 0 {
                    return Some(index);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn active_parameter(document: &Document, open: usize, offset: usize) -> usize {
    let mut depth = 0i64;
    let mut count = 0;
    for token in document.tokens.iter().skip(open + 1) {
        if token.span.end > offset {
            break;
        }
        match token.kind {
            TokenKind::Punct(Punct::LParen)
            | TokenKind::Punct(Punct::LBracket)
            | TokenKind::Punct(Punct::LBrace) => depth += 1,
            TokenKind::Punct(Punct::RParen)
            | TokenKind::Punct(Punct::RBracket)
            | TokenKind::Punct(Punct::RBrace) => depth -= 1,
            TokenKind::Punct(Punct::Comma) if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

fn signature_json(label: &str, params: &[String], doc: Option<&str>) -> Json {
    let parameters = params
        .iter()
        .map(|param| Json::object(vec![("label", Json::text(param.clone()))]))
        .collect();
    let mut fields = vec![
        ("label", Json::text(label.to_string())),
        ("parameters", Json::Array(parameters)),
    ];
    if let Some(doc) = doc {
        fields.push(("documentation", markdown(doc)));
    }
    Json::object(fields)
}

fn signature_label(symbol: &crate::symbols::Symbol) -> &str {
    &symbol.detail
}

fn signature_label_for_decl(function: &FnDecl) -> String {
    crate::symbols::signature(function, morrow_syntax::Visibility::Private)
}

fn params_of_detail(detail: &str) -> Vec<String> {
    let Some(open) = detail.find('(') else {
        return Vec::new();
    };
    let Some(close) = detail.rfind(')') else {
        return Vec::new();
    };
    let inner = &detail[open + 1..close];
    if inner.trim().is_empty() {
        return Vec::new();
    }
    let mut depth = 0;
    let mut parts = Vec::new();
    let mut current = String::new();
    for ch in inner.chars() {
        match ch {
            '<' | '(' | '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            '>' | ')' | ']' | '}' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    parts.push(current.trim().to_string());
    parts
}

// ---------------------------------------------------------------------------
// Definition and document symbols
// ---------------------------------------------------------------------------

pub fn definition(document: &Document, offset: usize) -> Json {
    let Some((word, span)) = document.word_at(offset) else {
        return Json::Null;
    };
    let mut previous = span.start;
    while previous > 0 && document.source.as_bytes()[previous - 1].is_ascii_whitespace() {
        previous -= 1;
    }
    let after_dot = previous > 0 && document.source.as_bytes()[previous - 1] == b'.';
    if after_dot {
        let dot = previous - 1;
        if let Some((module_index, rest)) = document.qualified_before(dot) {
            if let Some(location) = document.qualified_module_definition(module_index, &rest, word)
            {
                return Json::Array(vec![location]);
            }
        }
        if let Some(type_name) = document.receiver_type(dot) {
            if let Some(symbol) = document.symbols.resolve(word, offset, Some(&type_name)) {
                if matches!(symbol.kind, SymbolKind::Method | SymbolKind::Field) {
                    return Json::Array(vec![location(document, symbol)]);
                }
            }
            if let Some(location) = document.member_definition(&type_name, word) {
                return Json::Array(vec![location]);
            }
        }
    }
    let receiver = if after_dot {
        document.receiver_type(previous - 1)
    } else {
        None
    };
    if let Some(symbol) = document.symbols.resolve(word, offset, receiver.as_deref()) {
        return Json::Array(vec![location(document, symbol)]);
    }
    if !after_dot {
        if let Some(location) = document.unqualified_definition(word) {
            return Json::Array(vec![location]);
        }
    }
    Json::Null
}

fn location(document: &Document, symbol: &crate::symbols::Symbol) -> Json {
    Json::object(vec![
        ("uri", Json::text(document.uri.clone())),
        ("range", document.range(symbol.name_span)),
    ])
}

fn external_file_location(
    file: &crate::project::ExternalFile,
    symbol: &crate::symbols::Symbol,
) -> Json {
    let index = LineIndex::new(&file.source);
    let (start_line, start_character) = index.position(&file.source, symbol.name_span.start);
    let (end_line, end_character) = index.position(&file.source, symbol.name_span.end);
    Json::object(vec![
        ("uri", Json::text(format!("file://{}", file.path.display()))),
        (
            "range",
            Json::object(vec![
                (
                    "start",
                    Json::object(vec![
                        ("line", Json::Int(start_line as i64)),
                        ("character", Json::Int(start_character as i64)),
                    ]),
                ),
                (
                    "end",
                    Json::object(vec![
                        ("line", Json::Int(end_line as i64)),
                        ("character", Json::Int(end_character as i64)),
                    ]),
                ),
            ]),
        ),
    ])
}

pub fn document_symbols(document: &Document) -> Json {
    let mut symbols = Vec::new();
    for item in &document.analysis.program.items {
        match &item.kind {
            ItemKind::Function(function) => {
                symbols.push(document_symbol_from_fn(document, function, 12, None));
            }
            ItemKind::Constant(constant) => {
                symbols.push(Json::object(vec![
                    ("name", Json::text(constant.name.clone())),
                    (
                        "detail",
                        Json::text(
                            constant
                                .ty
                                .as_ref()
                                .map(|ty| format!(": {}", type_text(ty)))
                                .unwrap_or_default(),
                        ),
                    ),
                    ("kind", Json::Int(14)),
                    ("range", document.range(item.span)),
                    ("selectionRange", document.range(constant.name_span)),
                ]));
            }
            ItemKind::Struct(decl) => {
                let mut children: Vec<Json> = decl
                    .fields
                    .iter()
                    .map(|field| {
                        Json::object(vec![
                            ("name", Json::text(field.name.clone())),
                            ("detail", Json::text(type_text(&field.ty))),
                            ("kind", Json::Int(8)),
                            ("range", document.range(field.name_span)),
                            ("selectionRange", document.range(field.name_span)),
                        ])
                    })
                    .collect();
                for constructor in &decl.constructors {
                    children.push(document_symbol_from_fn(
                        document,
                        constructor,
                        9,
                        Some(decl.name.clone()),
                    ));
                }
                for method in &decl.methods {
                    children.push(document_symbol_from_fn(
                        document,
                        method,
                        6,
                        Some(decl.name.clone()),
                    ));
                }
                let detail = match &decl.kind {
                    StructKind::Alias(inner) => {
                        format!("alias {} = {}", decl.name, type_text(inner))
                    }
                    StructKind::Distinct(inner) => {
                        format!("type {} = distinct {}", decl.name, type_text(inner))
                    }
                    StructKind::Product => {
                        let fields = decl
                            .fields
                            .iter()
                            .map(|field| format!("{}: {}", field.name, type_text(&field.ty)))
                            .collect::<Vec<_>>()
                            .join(", ");
                        if decl.is_class {
                            let params = decl
                                .auto_params
                                .iter()
                                .map(|param| format!("{}: {}", param.name, type_text(&param.ty)))
                                .collect::<Vec<_>>()
                                .join(", ");
                            format!("class {}({params}) {{ {fields} }}", decl.name)
                        } else {
                            let prefix = match &decl.repr {
                                StructRepr::Struct => "@struct ".to_string(),
                                StructRepr::CStruct(c_name) => {
                                    format!("@cstruct(\"{c_name}\") ")
                                }
                                StructRepr::None => String::new(),
                            };
                            format!("{prefix}type {} = {{ {fields} }}", decl.name)
                        }
                    }
                };
                symbols.push(Json::object(vec![
                    ("name", Json::text(decl.name.clone())),
                    ("detail", Json::text(detail)),
                    ("kind", Json::Int(23)),
                    ("range", document.range(item.span)),
                    ("selectionRange", document.range(decl.name_span)),
                    ("children", Json::Array(children)),
                ]));
            }
            ItemKind::Enum(decl) => {
                let children = decl
                    .variants
                    .iter()
                    .map(|variant| {
                        Json::object(vec![
                            ("name", Json::text(variant.name.clone())),
                            ("detail", Json::text(decl.name.clone())),
                            ("kind", Json::Int(22)),
                            ("range", document.range(variant.span)),
                            ("selectionRange", document.range(variant.name_span)),
                        ])
                    })
                    .collect();
                symbols.push(Json::object(vec![
                    ("name", Json::text(decl.name.clone())),
                    ("detail", Json::text("enum")),
                    ("kind", Json::Int(10)),
                    ("range", document.range(item.span)),
                    ("selectionRange", document.range(decl.name_span)),
                    ("children", Json::Array(children)),
                ]));
            }
            ItemKind::Trait(decl) => {
                let children = decl
                    .methods
                    .iter()
                    .map(|method| document_symbol_from_fn(document, method, 6, None))
                    .collect();
                symbols.push(Json::object(vec![
                    ("name", Json::text(decl.name.clone())),
                    ("detail", Json::text("trait")),
                    ("kind", Json::Int(11)),
                    ("range", document.range(item.span)),
                    ("selectionRange", document.range(decl.name_span)),
                    ("children", Json::Array(children)),
                ]));
            }
            ItemKind::Extend(decl) => {
                let container = crate::symbols::base_type_name(&decl.target).unwrap_or_default();
                for method in &decl.methods {
                    symbols.push(document_symbol_from_fn(
                        document,
                        method,
                        6,
                        Some(container.clone()),
                    ));
                }
            }
            _ => {}
        }
    }
    Json::Array(symbols)
}

fn document_symbol_from_fn(
    document: &Document,
    function: &FnDecl,
    kind: i64,
    container: Option<String>,
) -> Json {
    let mut fields = vec![
        ("name", Json::text(function.name.clone())),
        (
            "detail",
            Json::text(crate::symbols::signature(
                function,
                morrow_syntax::Visibility::Private,
            )),
        ),
        ("kind", Json::Int(kind)),
        ("range", document.range(function.span)),
        ("selectionRange", document.range(function.name_span)),
    ];
    if let Some(container) = container {
        fields.push(("containerName", Json::text(container)));
    }
    Json::object(fields)
}

// ---------------------------------------------------------------------------
// Inlay hints
// ---------------------------------------------------------------------------

pub fn inlay_hints(document: &Document) -> Json {
    let mut hints = Vec::new();
    let mut seen = HashSet::new();
    for item in &document.analysis.program.items {
        match &item.kind {
            ItemKind::Function(function) => {
                if let FnBody::Block(block) = &function.body {
                    hints_in_block(document, block, &mut hints, &mut seen);
                }
            }
            ItemKind::Extend(decl) => {
                for method in &decl.methods {
                    if let FnBody::Block(block) = &method.body {
                        hints_in_block(document, block, &mut hints, &mut seen);
                    }
                }
            }
            _ => {}
        }
    }
    Json::Array(hints)
}

fn hints_in_block(
    document: &Document,
    block: &Block,
    hints: &mut Vec<Json>,
    seen: &mut HashSet<usize>,
) {
    for statement in &block.statements {
        match &statement.kind {
            StmtKind::Let {
                pattern, ty, value, ..
            } => {
                if ty.is_none() && matches!(pattern.kind, PatternKind::Binding { .. }) {
                    if let Some(found) = document.analysis.types.get(&value.span.start) {
                        push_type_hint(document, pattern.span.end, found, hints, seen);
                    }
                }
                hints_in_expr(document, value, hints, seen);
            }
            StmtKind::Var {
                name_span,
                ty,
                value,
                ..
            } => {
                if ty.is_none() {
                    if let Some(found) = value
                        .as_ref()
                        .and_then(|value| document.analysis.types.get(&value.span.start))
                    {
                        push_type_hint(document, name_span.end, found, hints, seen);
                    }
                }
                if let Some(value) = value {
                    hints_in_expr(document, value, hints, seen);
                }
            }
            StmtKind::Assign { place, value, .. } => {
                hints_in_expr(document, place, hints, seen);
                hints_in_expr(document, value, hints, seen);
            }
            StmtKind::Expr(expr) => hints_in_expr(document, expr, hints, seen),
            StmtKind::Return(Some(value)) | StmtKind::Throw(value) => {
                hints_in_expr(document, value, hints, seen)
            }
            StmtKind::Break {
                value: Some(value), ..
            } => hints_in_expr(document, value, hints, seen),
            StmtKind::Defer(inner) | StmtKind::Scope { block: inner } => {
                hints_in_block(document, inner, hints, seen)
            }
            StmtKind::Region { block: inner, .. } => hints_in_block(document, inner, hints, seen),
            StmtKind::Item(item) => {
                if let ItemKind::Function(function) = &item.kind {
                    if let FnBody::Block(inner) = &function.body {
                        hints_in_block(document, inner, hints, seen);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(tail) = &block.tail {
        hints_in_expr(document, tail, hints, seen);
    }
}

fn push_type_hint(
    document: &Document,
    offset: usize,
    ty: &Ty,
    hints: &mut Vec<Json>,
    seen: &mut HashSet<usize>,
) {
    if !seen.insert(offset) {
        return;
    }
    hints.push(Json::object(vec![
        ("position", document.position(offset)),
        ("label", Json::text(format!(": {ty}"))),
        ("kind", Json::Int(1)),
    ]));
}

fn hints_in_expr(
    document: &Document,
    expr: &Expr,
    hints: &mut Vec<Json>,
    seen: &mut HashSet<usize>,
) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Path(path) = &callee.kind {
                if path.len() == 1 {
                    if let Some(function) = document.function_decl(&path[0]) {
                        for (arg, param) in args.iter().zip(&function.params) {
                            if arg.name.is_some() {
                                continue;
                            }
                            let offset = arg.value.span.start;
                            if seen.insert(offset) {
                                hints.push(Json::object(vec![
                                    ("position", document.position(offset)),
                                    ("label", Json::text(format!("{}:", param.name))),
                                    ("kind", Json::Int(2)),
                                    ("paddingRight", Json::Bool(true)),
                                ]));
                            }
                        }
                    }
                }
            }
            hints_in_expr(document, callee, hints, seen);
            for arg in args {
                hints_in_expr(document, &arg.value, hints, seen);
            }
        }
        ExprKind::GenericCall { args, .. } => {
            for arg in args {
                hints_in_expr(document, &arg.value, hints, seen);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            hints_in_expr(document, receiver, hints, seen);
            for arg in args {
                hints_in_expr(document, &arg.value, hints, seen);
            }
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                hints_in_expr(document, item, hints, seen);
            }
        }
        ExprKind::Object(fields) | ExprKind::StructLit { fields, .. } => {
            for (_, value) in fields {
                hints_in_expr(document, value, hints, seen);
            }
        }
        ExprKind::MapLit(entries) => {
            for (key, value) in entries {
                hints_in_expr(document, key, hints, seen);
                hints_in_expr(document, value, hints, seen);
            }
        }
        ExprKind::Field { base, .. } | ExprKind::OptionalField { base, .. } => {
            hints_in_expr(document, base, hints, seen)
        }
        ExprKind::Index { base, index } => {
            hints_in_expr(document, base, hints, seen);
            hints_in_expr(document, index, hints, seen);
        }
        ExprKind::Unary { expr, .. } | ExprKind::Try(expr) | ExprKind::Cast { expr, .. } => {
            hints_in_expr(document, expr, hints, seen)
        }
        ExprKind::Binary { left, right, .. } => {
            hints_in_expr(document, left, hints, seen);
            hints_in_expr(document, right, hints, seen);
        }
        ExprKind::Range { start, end, .. } => {
            hints_in_expr(document, start, hints, seen);
            hints_in_expr(document, end, hints, seen);
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            hints_in_expr(document, cond, hints, seen);
            hints_in_block(document, then_block, hints, seen);
            if let Some(branch) = else_branch {
                hints_in_expr(document, branch, hints, seen);
            }
        }
        ExprKind::IfLet {
            value,
            then_block,
            else_branch,
            ..
        } => {
            hints_in_expr(document, value, hints, seen);
            hints_in_block(document, then_block, hints, seen);
            if let Some(branch) = else_branch {
                hints_in_expr(document, branch, hints, seen);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            hints_in_expr(document, scrutinee, hints, seen);
            for arm in arms {
                hints_in_expr(document, &arm.body, hints, seen);
            }
        }
        ExprKind::Loop { block, .. } | ExprKind::Block(block) | ExprKind::Unsafe(block) => {
            hints_in_block(document, block, hints, seen)
        }
        ExprKind::Spread(inner) => hints_in_expr(document, inner, hints, seen),
        ExprKind::While { cond, body, .. } => {
            hints_in_expr(document, cond, hints, seen);
            hints_in_block(document, body, hints, seen);
        }
        ExprKind::For { iter, body, .. } => {
            hints_in_expr(document, iter, hints, seen);
            hints_in_block(document, body, hints, seen);
        }
        ExprKind::Closure { body, .. } => hints_in_expr(document, body, hints, seen),
        ExprKind::Catch { expr, block, .. } => {
            hints_in_expr(document, expr, hints, seen);
            hints_in_block(document, block, hints, seen);
        }
        ExprKind::Return(value) => {
            if let Some(value) = value {
                hints_in_expr(document, value, hints, seen);
            }
        }
        ExprKind::Throw(value) => hints_in_expr(document, value, hints, seen),
        ExprKind::Break {
            value: Some(value), ..
        } => hints_in_expr(document, value, hints, seen),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Semantic tokens
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct SemToken {
    start: usize,
    end: usize,
    token_type: u32,
    modifiers: u32,
}

pub fn semantic_tokens(document: &Document) -> Json {
    let mut tokens: Vec<SemToken> = Vec::new();
    let mut previous: Option<&Token> = None;
    for token in &document.tokens {
        let mut token_type = None;
        let mut modifiers = 0;
        match &token.kind {
            TokenKind::Ident(name) => {
                if builtins::KEYWORDS.contains(&name.as_str()) || name == "map" {
                    token_type = Some("keyword");
                } else if previous.is_some_and(|previous| previous.same_punct(Punct::At)) {
                    token_type = Some("decorator");
                } else if previous.is_some_and(|previous| previous.same_punct(Punct::Dot)) {
                    token_type = Some("method");
                } else if let Some(symbol) = document
                    .symbols
                    .items
                    .iter()
                    .find(|symbol| symbol.name_span == token.span)
                {
                    token_type = Some(match symbol.kind {
                        SymbolKind::Function => "function",
                        SymbolKind::Method => "method",
                        SymbolKind::Type | SymbolKind::Enum => "type",
                        SymbolKind::Variant => "enumMember",
                        SymbolKind::Constant => "variable",
                        SymbolKind::Module => "namespace",
                        _ => "variable",
                    });
                    modifiers |= 1;
                } else if let Some(symbol) = document.symbols.resolve(name, token.span.start, None)
                {
                    token_type = Some(match symbol.kind {
                        SymbolKind::Function => "function",
                        SymbolKind::Method => "method",
                        SymbolKind::Type | SymbolKind::Enum => "type",
                        SymbolKind::Variant => "enumMember",
                        SymbolKind::Constant => "variable",
                        SymbolKind::Module => "namespace",
                        SymbolKind::Parameter => "parameter",
                        _ => "variable",
                    });
                } else if name.chars().next().is_some_and(char::is_uppercase) {
                    token_type = Some("type");
                } else {
                    token_type = Some("variable");
                }
            }
            TokenKind::Lifetime(_) => token_type = Some("label"),
            TokenKind::Int(_) | TokenKind::Float(_) => token_type = Some("number"),
            TokenKind::Text(_)
            | TokenKind::RawText(_)
            | TokenKind::Char(_)
            | TokenKind::Bytes(_) => token_type = Some("string"),
            TokenKind::Punct(punct) => {
                if is_operator(*punct) {
                    token_type = Some("operator");
                }
            }
            TokenKind::Newline | TokenKind::Eof => {}
        }
        if let Some(name) = token_type {
            if let Some(index) = TOKEN_TYPES.iter().position(|candidate| *candidate == name) {
                push_split(document, &mut tokens, token.span, index as u32, modifiers);
            }
        }
        previous = Some(token);
    }

    for comment in &document.comments {
        let modifiers = if comment.doc { 32 } else { 0 };
        if let Some(index) = TOKEN_TYPES.iter().position(|name| *name == "comment") {
            push_split(document, &mut tokens, comment.span, index as u32, modifiers);
        }
    }

    tokens.sort_by_key(|token| token.start);
    let mut data = Vec::new();
    let mut previous_line = 0u32;
    let mut previous_char = 0u32;
    for token in tokens {
        let (line, character) = document.index.position(&document.source, token.start);
        let length = document.source[token.start..token.end]
            .encode_utf16()
            .count();
        if length == 0 {
            continue;
        }
        let delta_line = line - previous_line;
        let delta_start = if delta_line == 0 {
            character - previous_char
        } else {
            character
        };
        data.push(Json::Int(delta_line as i64));
        data.push(Json::Int(delta_start as i64));
        data.push(Json::Int(length as i64));
        data.push(Json::Int(token.token_type as i64));
        data.push(Json::Int(token.modifiers as i64));
        previous_line = line;
        previous_char = character;
    }
    Json::object(vec![("data", Json::Array(data))])
}

fn push_split(
    document: &Document,
    out: &mut Vec<SemToken>,
    span: Span,
    token_type: u32,
    modifiers: u32,
) {
    let mut start = span.start;
    while start < span.end {
        let (line, _) = document.index.position(&document.source, start);
        let next_line = document.index.offset(&document.source, line + 1, 0);
        let end = span.end.min(next_line.max(start + 1));
        let mut trimmed_end = end;
        while trimmed_end > start
            && document.source.as_bytes()[trimmed_end - 1].is_ascii_whitespace()
        {
            trimmed_end -= 1;
        }
        if trimmed_end > start {
            out.push(SemToken {
                start,
                end: trimmed_end,
                token_type,
                modifiers,
            });
        }
        if end <= start {
            break;
        }
        start = end;
    }
}

fn is_operator(punct: Punct) -> bool {
    matches!(
        punct,
        Punct::DotDotLess
            | Punct::DotDotEq
            | Punct::Plus
            | Punct::Minus
            | Punct::Star
            | Punct::Slash
            | Punct::Percent
            | Punct::Eq
            | Punct::EqEq
            | Punct::NotEq
            | Punct::Lt
            | Punct::LtEq
            | Punct::Gt
            | Punct::GtEq
            | Punct::Amp
            | Punct::AmpAmp
            | Punct::Pipe
            | Punct::PipePipe
            | Punct::PipeGt
            | Punct::Caret
            | Punct::Tilde
            | Punct::Shl
            | Punct::Shr
            | Punct::PlusEq
            | Punct::MinusEq
            | Punct::StarEq
            | Punct::SlashEq
            | Punct::PercentEq
            | Punct::AmpEq
            | Punct::PipeEq
            | Punct::CaretEq
            | Punct::ShlEq
            | Punct::ShrEq
            | Punct::Arrow
            | Punct::FatArrow
            | Punct::Question
            | Punct::QuestionQuestion
            | Punct::Bang
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(source: &str) -> Document {
        Document::new("file:///test.morrow".to_string(), source.to_string(), false)
    }

    #[test]
    fn reports_diagnostics() {
        let doc = document("fn main() {\n    let x: Int = \"text\"\n}\n");
        let value = diagnostics(&doc);
        assert!(!value.as_array().unwrap().is_empty());
    }

    #[test]
    fn completes_methods_after_dot() {
        let source = "fn main() {\n    let name = \"Ada\"\n    name.\n}\n";
        let doc = document(source);
        let offset = source.find("name.\n").unwrap() + 5;
        let items = completion(&doc, offset);
        let labels = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(labels.contains(&"trim".to_string()), "{labels:?}");
        assert!(labels.contains(&"toUpper".to_string()), "{labels:?}");
    }

    #[test]
    fn hovers_functions_and_parameters() {
        let source = "/// Doubles a number.\nfn double(value: Int) -> Int = value * 2\nfn main() { print(double(2)) }\n";
        let doc = document(source);
        let offset = source.rfind("double").unwrap() + 1;
        let value = hover(&doc, offset);
        let text = value
            .get("contents")
            .unwrap()
            .get("value")
            .unwrap()
            .as_str()
            .unwrap();
        assert!(text.contains("fn double(value: Int) -> Int"));
        assert!(text.contains("Doubles a number."));
    }

    #[test]
    fn offers_signature_help() {
        let source = "fn add(a: Int, b: Int) -> Int = a + b\nfn main() { add(1, ) }\n";
        let doc = document(source);
        let offset = source.rfind("1, ").unwrap() + 3;
        let value = signature_help(&doc, offset);
        let signature = &value.get("signatures").unwrap().as_array().unwrap()[0];
        assert_eq!(
            signature.get("label").unwrap().as_str(),
            Some("fn add(a: Int, b: Int) -> Int")
        );
        assert_eq!(value.get("activeParameter").unwrap().as_i64(), Some(1));
    }

    #[test]
    fn inlay_hints_show_types_and_parameter_names() {
        let source =
            "fn add(a: Int, b: Int) -> Int = a + b\nfn main() {\n    let total = add(1, 2)\n}\n";
        let doc = document(source);
        let hints = inlay_hints(&doc);
        let hints = hints.as_array().unwrap();
        assert!(hints
            .iter()
            .any(|hint| hint.get("label").unwrap().as_str() == Some(": Int")));
        assert!(hints
            .iter()
            .any(|hint| hint.get("label").unwrap().as_str() == Some("a:")));
    }

    #[test]
    fn semantic_tokens_cover_comments_and_strings() {
        let source = "// A comment\nfn main() { print(\"hi\") }\n";
        let doc = document(source);
        let value = semantic_tokens(&doc);
        let data = value.get("data").unwrap().as_array().unwrap();
        assert!(data.len() >= 5 * 5);
        assert_eq!(data.len() % 5, 0);
    }

    #[test]
    fn works_inside_string_interpolation() {
        let source = "fn greet(name: Text) -> Text = \"Hi {name}\"\nfn main() {\n    print(\"value {greet(\\\"x\\\")}\")\n}\n";
        let doc = document(source);
        let offset = source.find("greet(\\\"").unwrap() + 2;
        let hovered = hover(&doc, offset);
        let text = hovered
            .get("contents")
            .unwrap()
            .get("value")
            .unwrap()
            .as_str()
            .unwrap();
        assert!(text.contains("fn greet(name: Text) -> Text"), "{text}");
        let after_paren = source.find("greet(\\\"").unwrap() + 6;
        let signature = signature_help(&doc, after_paren);
        assert_eq!(
            signature.get("signatures").unwrap().as_array().unwrap()[0]
                .get("label")
                .unwrap()
                .as_str(),
            Some("fn greet(name: Text) -> Text")
        );
    }

    #[test]
    fn completes_and_hovers_new_collection_and_text_members() {
        let source = "fn main() {\n    var q: Queue<Int> = Queue.new()\n    q.\n}\n";
        let doc = document(source);
        let offset = source.find("q.\n").unwrap() + 2;
        let items = completion(&doc, offset);
        let labels = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        for method in ["enqueue", "dequeue", "front", "back", "values", "len"] {
            assert!(labels.contains(&method.to_string()), "{labels:?}");
        }

        let builder_source = "fn main() {\n    var b = TextBuilder.new()\n    b.\n}\n";
        let builder_doc = document(builder_source);
        let builder_offset = builder_source.find("b.\n").unwrap() + 2;
        let builder_items = completion(&builder_doc, builder_offset);
        let builder_labels = builder_items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        for method in ["append", "appendChar", "appendLine", "clear", "build"] {
            assert!(
                builder_labels.contains(&method.to_string()),
                "{builder_labels:?}"
            );
        }

        let constructor_source = "fn main() {\n    let q = Queue.\n}\n";
        let constructor_doc = document(constructor_source);
        let constructor_offset = constructor_source.find("Queue.").unwrap() + 6;
        let constructor_items = completion(&constructor_doc, constructor_offset);
        let constructor_labels = constructor_items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(
            constructor_labels.contains(&"new".to_string()),
            "{constructor_labels:?}"
        );
        assert!(
            constructor_labels.contains(&"of".to_string()),
            "{constructor_labels:?}"
        );

        let hover_source =
            "fn main() {\n    let q: Queue<Int> = Queue.of(1)\n    q.enqueue(2)\n}\n";
        let hover_doc = document(hover_source);
        let hovered = hover(&hover_doc, hover_source.find("enqueue").unwrap() + 1);
        let text = hovered
            .get("contents")
            .unwrap()
            .get("value")
            .unwrap()
            .as_str()
            .unwrap();
        assert!(text.contains("fn enqueue(value: T)"), "{text}");

        let text_hover_source = "fn main() {\n    print(std.text.encodeHex(\"hi\"))\n}\n";
        let text_doc = document(text_hover_source);
        let text_hovered = hover(&text_doc, text_hover_source.find("encodeHex").unwrap() + 2);
        let text_value = text_hovered
            .get("contents")
            .unwrap()
            .get("value")
            .unwrap()
            .as_str()
            .unwrap();
        assert!(text_value.contains("std.text.encodeHex"), "{text_value}");

        let module_source = "fn main() {\n    std.text.\n}\n";
        let module_doc = document(module_source);
        let module_offset = module_source.find("std.text.").unwrap() + 9;
        let module_items = completion(&module_doc, module_offset);
        let module_labels = module_items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(
            module_labels.contains(&"encodeHex".to_string()),
            "{module_labels:?}"
        );
        assert!(
            module_labels.contains(&"decodeBase64".to_string()),
            "{module_labels:?}"
        );
        assert!(
            module_labels.contains(&"fromCodePoints".to_string()),
            "{module_labels:?}"
        );

        let partial_source = "fn main() {\n    std.text.enc\n}\n";
        let partial_doc = document(partial_source);
        let partial_offset = partial_source.find("std.text.enc").unwrap() + 12;
        let partial_items = completion(&partial_doc, partial_offset);
        let partial_labels = partial_items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(
            partial_labels.contains(&"encodeHex".to_string()),
            "{partial_labels:?}"
        );
        assert!(
            partial_labels.contains(&"encodeBase64".to_string()),
            "{partial_labels:?}"
        );
        assert!(
            !partial_labels.contains(&"decodeHex".to_string()),
            "{partial_labels:?}"
        );

        let signature_source = "fn main() { print(std.text.encodeHex(\"hi\")) }\n";
        let signature_doc = document(signature_source);
        let signature_offset = signature_source.find("\"hi\"").unwrap() + 2;
        let signature_value = signature_help(&signature_doc, signature_offset);
        let signature = &signature_value
            .get("signatures")
            .unwrap()
            .as_array()
            .unwrap()[0];
        assert_eq!(
            signature.get("label").unwrap().as_str(),
            Some("fn std.text.encodeHex(text: Text) -> Text")
        );
        assert_eq!(
            signature_value.get("activeParameter").unwrap().as_i64(),
            Some(0)
        );
    }

    #[test]
    fn completes_type_constructors_and_hovers_them() {
        let source = "fn main() {\n    let value = Json.\n}\n";
        let doc = document(source);
        let offset = source.find("Json.").unwrap() + 5;
        let items = completion(&doc, offset);
        let labels = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(labels.contains(&"parse".to_string()), "{labels:?}");
        assert!(labels.contains(&"decode".to_string()), "{labels:?}");

        let code = "fn main() { let parsed = Json.parse(\"{}\") }\n";
        let doc = document(code);
        let hovered = hover(&doc, code.find("Json.parse").unwrap() + 6);
        let text = hovered
            .get("contents")
            .unwrap()
            .get("value")
            .unwrap()
            .as_str()
            .unwrap();
        assert!(text.contains("fn Json.parse(text: Text)"), "{text}");
    }

    #[test]
    fn completes_methods_inside_interpolation() {
        let source = "fn main() {\n    let user = \"Ada\"\n    print(\"Hi {user.\")\n}\n";
        let doc = document(source);
        let offset = source.find("user.\"").unwrap() + 5;
        let items = completion(&doc, offset);
        let labels = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.get("label").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(labels.contains(&"trim".to_string()), "{labels:?}");
    }

    #[test]
    fn lists_document_symbols() {
        let source = "type Point = { x: Float }\nfn main() {}\n";
        let doc = document(source);
        let symbols = document_symbols(&doc);
        let names = symbols
            .as_array()
            .unwrap()
            .iter()
            .map(|symbol| symbol.get("name").unwrap().as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["Point".to_string(), "main".to_string()]);
    }
}
