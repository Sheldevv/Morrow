//! Recursive-descent parser for the normative Morrow grammar.
//!
//! Newlines are significant (spec 01 §1.1). The parser consumes them at
//! statement boundaries and after operators, and keeps the rule in this file.
//! Expressions never skip a newline unless the previous token continues the
//! line or the parser is inside `(...)` or `[...]`.

use crate::ast::*;
use crate::leniency::LeniencyConfig;
use crate::lexer::{lex, Punct, Token, TokenKind};
use morrow_diagnostics::{Diagnostic, Span};

pub struct ParseResult {
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_program(source: &str) -> ParseResult {
    let lexed = lex(source);
    let mut parser = Parser {
        source,
        tokens: lexed.tokens,
        pos: 0,
        diagnostics: lexed.diagnostics,
        nesting: 0,
    };
    let program = parser.parse_items();
    ParseResult {
        program,
        diagnostics: parser.diagnostics,
    }
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    diagnostics: Vec<Diagnostic>,
    /// Greater than zero inside `(...)` and `[...]`, where newlines are
    /// insignificant.
    nesting: usize,
}

impl<'a> Parser<'a> {
    fn parse_items(&mut self) -> Program {
        let start = self.span().start;
        let mut file_attributes = Vec::new();
        let mut seen_item = false;
        let mut items = Vec::new();
        loop {
            self.skip_newlines();
            if self.at_eof() {
                break;
            }
            if self.at_punct(Punct::At) && self.file_attribute_ahead() {
                let attribute = self.parse_one_attribute();
                if seen_item {
                    self.error(
                        "P0016",
                        "`@file:` attributes must appear before any item",
                        attribute.span,
                    );
                } else {
                    file_attributes.push(attribute);
                }
                continue;
            }
            seen_item = true;
            let before = self.pos;
            let item = self.parse_item();
            if let Some(item) = item {
                items.push(item);
            }
            if self.pos == before {
                // Guarantee progress even after a malformed item.
                self.bump();
            }
        }
        Program {
            file_attributes,
            default_leniency: LeniencyConfig::default(),
            items,
            span: Span::new(start, self.span().end),
        }
    }

    fn file_attribute_ahead(&self) -> bool {
        matches!(self.peek_kind(1), TokenKind::Ident(name) if name == "file")
            && matches!(self.peek_kind(2), TokenKind::Punct(Punct::Colon))
    }

    // ------------------------------------------------------------------
    // Token helpers
    // ------------------------------------------------------------------

    fn current(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn kind(&self) -> &TokenKind {
        &self.current().kind
    }

    fn span(&self) -> Span {
        self.current().span
    }

    fn at_eof(&self) -> bool {
        matches!(self.kind(), TokenKind::Eof)
    }

    fn at_punct(&self, punct: Punct) -> bool {
        self.current().same_punct(punct)
    }

    fn at_kw(&self, keyword: &str) -> bool {
        matches!(self.kind(), TokenKind::Ident(name) if name == keyword)
    }

    fn peek_kind(&self, offset: usize) -> &TokenKind {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)].kind
    }

    fn bump(&mut self) -> Token {
        let token = self.current().clone();
        if !matches!(token.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        token
    }

    fn eat_punct(&mut self, punct: Punct) -> bool {
        if self.at_punct(punct) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, keyword: &str) -> bool {
        if self.at_kw(keyword) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, punct: Punct) -> bool {
        if self.eat_punct(punct) {
            return true;
        }
        self.error(
            "P0001",
            format!("expected `{}`, found {}", punct.text(), self.describe()),
            self.span(),
        );
        false
    }

    fn expect_kw(&mut self, keyword: &str) -> bool {
        if self.eat_kw(keyword) {
            return true;
        }
        self.error(
            "P0001",
            format!("expected `{keyword}`, found {}", self.describe()),
            self.span(),
        );
        false
    }

    fn expect_ident(&mut self) -> (String, Span) {
        if let TokenKind::Ident(name) = self.kind().clone() {
            let span = self.span();
            self.bump();
            (name, span)
        } else {
            self.error(
                "P0002",
                format!("expected a name, found {}", self.describe()),
                self.span(),
            );
            ("<error>".to_string(), self.span())
        }
    }

    fn describe(&self) -> String {
        match self.kind() {
            TokenKind::Eof => "end of file".to_string(),
            TokenKind::Newline => "a new line".to_string(),
            TokenKind::Ident(name) => format!("`{name}`"),
            TokenKind::Int(value) => format!("`{value}`"),
            TokenKind::Float(value) => format!("`{value}`"),
            TokenKind::Text(_) => "a text literal".to_string(),
            TokenKind::RawText(_) => "a raw text literal".to_string(),
            TokenKind::Char(ch) => format!("`'{ch}'`"),
            TokenKind::Bytes(_) => "a byte literal".to_string(),
            TokenKind::Lifetime(name) => format!("`'{name}`"),
            TokenKind::Punct(punct) => format!("`{}`", punct.text()),
        }
    }

    fn error(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(code, message, span));
    }

    fn skip_newlines(&mut self) {
        while matches!(self.kind(), TokenKind::Newline) {
            self.bump();
        }
    }

    fn soft(&mut self) {
        if self.nesting > 0 {
            self.skip_newlines();
        }
    }

    fn at_terminator(&self) -> bool {
        matches!(self.kind(), TokenKind::Newline | TokenKind::Eof)
            || self.at_punct(Punct::Semi)
            || self.at_punct(Punct::RBrace)
    }

    fn recover_to_terminator(&mut self) {
        while !self.at_eof()
            && !matches!(self.kind(), TokenKind::Newline)
            && !self.at_punct(Punct::Semi)
            && !self.at_punct(Punct::RBrace)
        {
            self.bump();
        }
        if matches!(self.kind(), TokenKind::Newline) || self.at_punct(Punct::Semi) {
            self.bump();
        }
    }

    fn next_nonspace_is_kw(&self, keyword: &str) -> bool {
        let mut index = self.pos;
        while matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::Newline)
        ) {
            index += 1;
        }
        matches!(self.tokens.get(index).map(|t| &t.kind), Some(TokenKind::Ident(name)) if name == keyword)
    }

    // ------------------------------------------------------------------
    // Items
    // ------------------------------------------------------------------

    fn parse_item(&mut self) -> Option<Item> {
        let start = self.span().start;
        let attributes = self.parse_attributes();
        let visibility = self.parse_visibility();
        if self.at_eof() {
            return None;
        }
        let kind = if self.at_kw("fn") {
            ItemKind::Function(self.parse_fn(attributes.clone()))
        } else if self.at_kw("unsafe") || self.at_kw("comptime") {
            ItemKind::Function(self.parse_fn(attributes.clone()))
        } else if self.at_kw("const") {
            ItemKind::Constant(self.parse_const())
        } else if self.at_kw("type") {
            match self.parse_type_decl() {
                Some(decl) => ItemKind::Struct(decl),
                None => return None,
            }
        } else if self.at_kw("enum") {
            ItemKind::Enum(self.parse_enum())
        } else if self.at_kw("extend") {
            ItemKind::Extend(self.parse_extend())
        } else if self.at_kw("trait") {
            ItemKind::Trait(self.parse_trait()?)
        } else if self.at_kw("use") {
            ItemKind::Use(self.parse_use())
        } else if self.at_kw("extern") {
            self.skip_balanced_block();
            self.error(
                "P0100",
                "`extern` blocks are parsed but FFI is not implemented yet",
                Span::new(start, self.span().end),
            );
            ItemKind::Unsupported {
                keyword: "extern".into(),
            }
        } else if self.at_kw("static") {
            self.recover_to_terminator();
            self.error(
                "P0101",
                "`static` is parsed but not implemented yet",
                Span::new(start, self.span().end),
            );
            ItemKind::Unsupported {
                keyword: "static".into(),
            }
        } else if self.at_kw("region") {
            self.skip_balanced_block();
            self.error(
                "P0103",
                "top-level `region` declarations are parsed but not implemented yet",
                Span::new(start, self.span().end),
            );
            ItemKind::Unsupported {
                keyword: "region".into(),
            }
        } else {
            self.error(
                "P0004",
                format!("expected an item, found {}", self.describe()),
                self.span(),
            );
            self.recover_to_terminator();
            return None;
        };
        Some(Item {
            attributes,
            visibility,
            kind,
            span: Span::new(start, self.span().end),
        })
    }

    fn parse_attributes(&mut self) -> Vec<Attribute> {
        let mut attributes = Vec::new();
        loop {
            self.skip_newlines();
            if !self.at_punct(Punct::At) {
                break;
            }
            let attribute = self.parse_one_attribute();
            if attribute.qualifier.is_some() {
                self.error(
                    "P0016",
                    "`@file:` attributes are only allowed at the top of a file; other qualifiers are not supported",
                    attribute.span,
                );
            }
            attributes.push(attribute);
            self.skip_newlines();
        }
        attributes
    }

    fn parse_one_attribute(&mut self) -> Attribute {
        let start = self.span().start;
        self.bump();
        let (first, _) = self.expect_ident();
        let (qualifier, name) = if self.eat_punct(Punct::Colon) {
            let (name, _) = self.expect_ident();
            (Some(first), name)
        } else {
            (None, first)
        };
        let mut args = Vec::new();
        if self.eat_punct(Punct::LParen) {
            let mut depth = 1;
            while depth > 0 && !self.at_eof() {
                match self.kind().clone() {
                    TokenKind::Punct(Punct::LParen) => {
                        depth += 1;
                        self.bump();
                    }
                    TokenKind::Punct(Punct::RParen) => {
                        depth -= 1;
                        self.bump();
                    }
                    TokenKind::Ident(value) => {
                        args.push(value);
                        self.bump();
                    }
                    TokenKind::Text(value) | TokenKind::RawText(value) => {
                        args.push(value);
                        self.bump();
                    }
                    TokenKind::Newline => {
                        self.bump();
                    }
                    _ => {
                        self.bump();
                    }
                }
            }
        }
        Attribute {
            name,
            qualifier,
            args,
            span: Span::new(start, self.span().end),
        }
    }

    fn parse_visibility(&mut self) -> Visibility {
        if self.eat_kw("pub") {
            if self.at_punct(Punct::LParen) {
                let save = self.pos;
                self.bump();
                if self.eat_kw("package") && self.eat_punct(Punct::RParen) {
                    return Visibility::Package;
                }
                self.pos = save;
            }
            Visibility::Public
        } else {
            Visibility::Private
        }
    }

    fn parse_fn(&mut self, attributes: Vec<Attribute>) -> FnDecl {
        let start = self.span().start;
        let _ = attributes;
        let is_unsafe = self.eat_kw("unsafe");
        let is_comptime = self.eat_kw("comptime");
        self.expect_kw("fn");
        let (name, name_span) = self.expect_ident();
        let generics = self.parse_generic_param_names();
        self.expect_punct(Punct::LParen);
        self.nesting += 1;
        let mut params = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RParen) && !self.at_eof() {
            let param_start = self.span().start;
            let mut dots = 0usize;
            while self.eat_punct(Punct::Dot) {
                dots += 1;
            }
            if dots > 0 && dots != 3 {
                self.error(
                    "P0012",
                    "a variadic parameter marker is `...` (three dots)",
                    Span::new(param_start, self.span().end),
                );
            }
            let variadic = dots == 3;
            let (param_name, param_name_span) = self.expect_ident();
            self.expect_punct(Punct::Colon);
            let ty = self.parse_type();
            let mode = ParamMode::from_type(&ty);
            let default = if self.eat_punct(Punct::Eq) {
                Some(self.parse_expr())
            } else {
                None
            };
            params.push(Param {
                name: param_name,
                name_span: param_name_span,
                ty,
                mode,
                default,
                variadic,
            });
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
            let _ = param_start;
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RParen);
        let ret = if self.eat_punct(Punct::Arrow) {
            Some(self.parse_type())
        } else {
            None
        };
        let mut is_pure = self.eat_kw("pure");
        let mut throws = Vec::new();
        if self.eat_kw("throws") {
            loop {
                throws.push(self.parse_type());
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        is_pure |= self.eat_kw("pure");
        if self.eat_kw("where") {
            // Bounds are parsed by skipping to the body; trait solving is not
            // implemented yet.
            while !self.at_punct(Punct::LBrace)
                && !self.at_punct(Punct::Eq)
                && !self.at_kw("requires")
                && !self.at_kw("ensures")
                && !self.at_eof()
            {
                self.bump();
            }
        }
        let mut requires = Vec::new();
        while self.eat_kw("requires") {
            requires.push(self.parse_expr());
            self.skip_newlines();
        }
        let mut ensures = Vec::new();
        while self.eat_kw("ensures") {
            ensures.push(self.parse_expr());
            self.skip_newlines();
        }
        is_pure |= self.eat_kw("pure");
        let body = if self.eat_punct(Punct::Eq) {
            FnBody::Expr(Box::new(self.parse_expr()))
        } else if self.at_punct(Punct::LBrace) {
            FnBody::Block(self.parse_block())
        } else {
            self.error("P0005", "expected a function body", self.span());
            FnBody::Block(Block {
                attributes: Vec::new(),
                statements: Vec::new(),
                tail: None,
                span: self.span(),
            })
        };
        FnDecl {
            attributes,
            name,
            name_span,
            generics,
            params,
            ret,
            throws,
            body,
            is_pure,
            is_unsafe,
            is_comptime,
            requires,
            ensures,
            span: Span::new(start, self.span().end),
        }
    }

    fn parse_generic_param_names(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        if !self.at_punct(Punct::Lt) {
            return names;
        }
        self.bump();
        let mut depth = 1;
        let mut expect_name = true;
        while depth > 0 && !self.at_eof() {
            match self.kind().clone() {
                TokenKind::Punct(Punct::Lt) => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::Punct(Punct::Gt) => {
                    depth -= 1;
                    self.bump();
                }
                TokenKind::Ident(name) => {
                    if depth == 1 && (expect_name || name == "const") {
                        if name != "const" {
                            names.push(name);
                        }
                        expect_name = false;
                    }
                    self.bump();
                }
                TokenKind::Punct(Punct::Comma) if depth == 1 => {
                    expect_name = true;
                    self.bump();
                }
                TokenKind::Newline => {
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
        names
    }

    fn parse_const(&mut self) -> ConstDecl {
        let start = self.span().start;
        self.bump(); // const
        let (name, name_span) = self.expect_ident();
        let ty = if self.eat_punct(Punct::Colon) {
            Some(self.parse_type())
        } else {
            None
        };
        if !self.expect_punct(Punct::Eq) {
            self.recover_to_terminator();
        }
        let value = self.parse_expr();
        let _ = start;
        ConstDecl {
            name,
            name_span,
            ty,
            value,
        }
    }

    fn parse_type_decl(&mut self) -> Option<StructDecl> {
        self.bump(); // type
        let (name, name_span) = self.expect_ident();
        let generics = self.parse_generic_param_names();
        if !self.expect_punct(Punct::Eq) {
            return None;
        }
        if self.eat_kw("distinct") {
            let ty = self.parse_type();
            return Some(StructDecl {
                name,
                name_span,
                generics,
                kind: StructKind::Distinct(ty),
                fields: Vec::new(),
            });
        }
        if self.at_punct(Punct::LBrace) && self.braced_body_is_map_type() {
            let ty = self.parse_type();
            return Some(StructDecl {
                name,
                name_span,
                generics,
                kind: StructKind::Alias(ty),
                fields: Vec::new(),
            });
        }
        if self.at_punct(Punct::LBrace) {
            let fields = self.parse_fields();
            return Some(StructDecl {
                name,
                name_span,
                generics,
                kind: StructKind::Product,
                fields,
            });
        }
        let ty = self.parse_type();
        Some(StructDecl {
            name,
            name_span,
            generics,
            kind: StructKind::Alias(ty),
            fields: Vec::new(),
        })
    }

    /// A braced body after `type Name =` keeps its old product meaning when the
    /// first entry is a lower-case field name. A type-looking first entry means
    /// the body is the concise map type `{K: V}`. This keeps every existing
    /// one-field record declaration valid while allowing `{Text: Int[]}`.
    fn braced_body_is_map_type(&self) -> bool {
        if !self.at_punct(Punct::LBrace) {
            return false;
        }
        let mut offset = 1;
        while matches!(self.peek_kind(offset), TokenKind::Newline) {
            offset += 1;
        }
        match self.peek_kind(offset) {
            TokenKind::Punct(Punct::LBracket)
            | TokenKind::Punct(Punct::LParen)
            | TokenKind::Punct(Punct::Amp)
            | TokenKind::Punct(Punct::LBrace) => true,
            TokenKind::Ident(name) => {
                matches!(name.as_str(), "view" | "mut" | "fn" | "dyn")
                    || name
                        .chars()
                        .next()
                        .is_some_and(|first| first.is_uppercase())
            }
            _ => false,
        }
    }

    fn parse_fields(&mut self) -> Vec<Field> {
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut fields = Vec::new();
        loop {
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) || self.at_eof() {
                break;
            }
            if self.at_punct(Punct::Comma) {
                self.bump();
                continue;
            }
            let _ = self.parse_attributes();
            let public = matches!(
                self.parse_visibility(),
                Visibility::Public | Visibility::Package
            );
            let (name, name_span) = self.expect_ident();
            self.expect_punct(Punct::Colon);
            let ty = self.parse_type();
            let default = if self.eat_punct(Punct::Eq) {
                Some(self.parse_expr())
            } else {
                None
            };
            fields.push(Field {
                name,
                name_span,
                ty,
                default,
                public,
            });
            self.skip_newlines();
            let _ = self.eat_punct(Punct::Comma);
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        fields
    }

    fn parse_enum(&mut self) -> EnumDecl {
        self.bump(); // enum
        let (name, name_span) = self.expect_ident();
        let generics = self.parse_generic_param_names();
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut variants = Vec::new();
        loop {
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) || self.at_eof() {
                break;
            }
            if self.at_punct(Punct::Comma) {
                self.bump();
                continue;
            }
            let start = self.span().start;
            let _ = self.parse_attributes();
            let (variant_name, variant_name_span) = self.expect_ident();
            let fields = if self.eat_punct(Punct::LParen) {
                self.nesting += 1;
                let mut fields = Vec::new();
                self.skip_newlines();
                while !self.at_punct(Punct::RParen) && !self.at_eof() {
                    let field_start = self.span().start;
                    let is_named = matches!(self.kind(), TokenKind::Ident(_))
                        && matches!(self.peek_kind(1), TokenKind::Punct(Punct::Colon));
                    if is_named {
                        let (field_name, field_span) = self.expect_ident();
                        self.expect_punct(Punct::Colon);
                        let ty = self.parse_type();
                        fields.push(Field {
                            name: field_name,
                            name_span: field_span,
                            ty,
                            default: None,
                            public: true,
                        });
                    } else {
                        let ty = self.parse_type();
                        let index = fields.len();
                        fields.push(Field {
                            name: format!("{index}"),
                            name_span: Span::new(field_start, field_start),
                            ty,
                            default: None,
                            public: true,
                        });
                    }
                    self.skip_newlines();
                    if !self.eat_punct(Punct::Comma) {
                        break;
                    }
                    self.skip_newlines();
                }
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RParen);
                VariantFields::Named(fields)
            } else if self.at_punct(Punct::LBrace) {
                let fields = self.parse_fields();
                VariantFields::Named(fields)
            } else {
                VariantFields::Unit
            };
            variants.push(Variant {
                name: variant_name,
                name_span: variant_name_span,
                fields,
                span: Span::new(start, self.span().end),
            });
            self.skip_newlines();
            let _ = self.eat_punct(Punct::Comma);
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        EnumDecl {
            name,
            name_span,
            generics,
            variants,
        }
    }

    fn parse_extend(&mut self) -> ExtendDecl {
        let start = self.span().start;
        self.bump(); // extend
        let target = self.parse_type();
        let mut traits = Vec::new();
        if self.eat_punct(Punct::Colon) {
            loop {
                traits.push(self.parse_type());
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        if !traits.is_empty() {
            self.error(
                "P0102",
                "trait conformance is parsed but not implemented yet",
                Span::new(start, self.span().end),
            );
        }
        self.expect_punct(Punct::LBrace);
        let mut methods = Vec::new();
        loop {
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) || self.at_eof() {
                break;
            }
            let attributes = self.parse_attributes();
            let _ = self.parse_visibility();
            if self.at_kw("unsafe") && self.next_nonspace_is_kw("fn") {
                methods.push(self.parse_fn(attributes));
            } else if self.at_kw("fn") {
                methods.push(self.parse_fn(attributes));
            } else {
                self.error("P0006", "expected a method in `extend`", self.span());
                self.recover_to_terminator();
            }
        }
        self.expect_punct(Punct::RBrace);
        ExtendDecl {
            target,
            traits,
            methods,
            span: Span::new(start, self.span().end),
        }
    }

    fn parse_trait(&mut self) -> Option<TraitDecl> {
        self.bump(); // trait
        let (name, name_span) = self.expect_ident();
        self.parse_generic_param_names();
        if self.eat_punct(Punct::Colon) {
            while !self.at_punct(Punct::LBrace) && !self.at_eof() {
                self.bump();
            }
        }
        let mut depth: usize = 0;
        let start = self.span().start;
        while !self.at_eof() {
            if self.at_punct(Punct::LBrace) {
                depth += 1;
            } else if self.at_punct(Punct::RBrace) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    self.bump();
                    break;
                }
            }
            self.bump();
        }
        self.error(
            "P0102",
            "traits are parsed but trait checking is not implemented yet",
            Span::new(start, self.span().end),
        );
        Some(TraitDecl {
            name,
            name_span,
            methods: Vec::new(),
        })
    }

    fn parse_use(&mut self) -> UseDecl {
        let start = self.span().start;
        self.bump(); // use
        let mut path = Vec::new();
        if let TokenKind::Ident(name) = self.kind().clone() {
            path.push(name);
            self.bump();
        }
        while self.eat_punct(Punct::Dot) {
            if self.at_punct(Punct::LBrace) {
                // Group import: `use std.{io, fs}`. Parsed and ignored.
                let mut depth = 0;
                while !self.at_eof() {
                    if self.at_punct(Punct::LBrace) {
                        depth += 1;
                    } else if self.at_punct(Punct::RBrace) {
                        depth -= 1;
                        if depth == 0 {
                            self.bump();
                            break;
                        }
                    }
                    self.bump();
                }
                break;
            }
            if let TokenKind::Ident(name) = self.kind().clone() {
                path.push(name);
                self.bump();
            } else {
                break;
            }
        }
        let alias = if self.eat_kw("as") {
            Some(self.expect_ident().0)
        } else {
            None
        };
        UseDecl {
            path,
            alias,
            span: Span::new(start, self.span().end),
        }
    }

    fn skip_balanced_block(&mut self) {
        while !self.at_punct(Punct::LBrace) && !self.at_eof() {
            self.bump();
        }
        if self.at_eof() {
            return;
        }
        let mut depth: usize = 0;
        while !self.at_eof() {
            if self.at_punct(Punct::LBrace) {
                depth += 1;
            } else if self.at_punct(Punct::RBrace) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    self.bump();
                    return;
                }
            }
            self.bump();
        }
    }

    // ------------------------------------------------------------------
    // Types
    // ------------------------------------------------------------------

    fn parse_type(&mut self) -> TypeExpr {
        self.soft();
        let start = self.span().start;
        let kind = if self.eat_punct(Punct::Amp) || self.eat_kw("view") {
            TypeKind::Read(Box::new(self.parse_type()))
        } else if self.eat_kw("mut") {
            TypeKind::Write(Box::new(self.parse_type()))
        } else if self.eat_kw("dyn") {
            let mut bounds = Vec::new();
            loop {
                let (name, _) = self.expect_ident();
                bounds.push(name);
                if !self.eat_punct(Punct::Plus) {
                    break;
                }
            }
            TypeKind::Dyn(bounds)
        } else if self.eat_kw("fn") {
            self.expect_punct(Punct::LParen);
            self.nesting += 1;
            let mut params = Vec::new();
            self.skip_newlines();
            while !self.at_punct(Punct::RParen) && !self.at_eof() {
                params.push(self.parse_type());
                self.skip_newlines();
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                self.skip_newlines();
            }
            self.nesting = self.nesting.saturating_sub(1);
            self.expect_punct(Punct::RParen);
            let ret = if self.eat_punct(Punct::Arrow) {
                self.parse_type()
            } else {
                TypeExpr {
                    kind: TypeKind::Tuple(Vec::new()),
                    span: Span::new(self.span().start, self.span().end),
                }
            };
            let mut throws = Vec::new();
            if self.eat_kw("throws") {
                loop {
                    throws.push(self.parse_type());
                    if !self.eat_punct(Punct::Comma) {
                        break;
                    }
                }
            }
            let _ = self.eat_kw("pure");
            TypeKind::Function {
                params,
                ret: Box::new(ret),
                throws,
            }
        } else if self.at_punct(Punct::LParen) {
            self.bump();
            self.nesting += 1;
            let mut types = Vec::new();
            self.skip_newlines();
            while !self.at_punct(Punct::RParen) && !self.at_eof() {
                types.push(self.parse_type());
                self.skip_newlines();
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                self.skip_newlines();
            }
            self.nesting = self.nesting.saturating_sub(1);
            self.expect_punct(Punct::RParen);
            TypeKind::Tuple(types)
        } else if self.eat_punct(Punct::LBracket) {
            self.nesting += 1;
            let inner = self.parse_type();
            if self.eat_punct(Punct::Semi) {
                let length_expr = self.parse_expr();
                let length = match length_expr.kind {
                    ExprKind::Int(value) if value >= 0 => value as usize,
                    _ => {
                        self.error(
                            "P0007",
                            "array length must be an integer literal",
                            length_expr.span,
                        );
                        0
                    }
                };
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RBracket);
                TypeKind::Array(Box::new(inner), length)
            } else {
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RBracket);
                TypeKind::Slice(Box::new(inner))
            }
        } else if self.eat_punct(Punct::LBrace) {
            self.nesting += 1;
            self.skip_newlines();
            let key = self.parse_type();
            self.skip_newlines();
            self.expect_punct(Punct::Colon);
            self.skip_newlines();
            let value = self.parse_type();
            self.skip_newlines();
            self.nesting = self.nesting.saturating_sub(1);
            self.expect_punct(Punct::RBrace);
            TypeKind::Map(Box::new(key), Box::new(value))
        } else {
            let path = self.parse_path();
            let args = if self.at_punct(Punct::Lt) {
                self.parse_type_args()
            } else {
                Vec::new()
            };
            TypeKind::Path { path, args }
        };
        let mut ty = TypeExpr {
            kind,
            span: Span::new(start, self.span().end),
        };
        if self.at_punct(Punct::At) {
            self.bump();
            if matches!(self.kind(), TokenKind::Lifetime(_)) {
                let token = self.bump();
                ty.span = ty.span.join(token.span);
            }
        }
        // Suffixes bind from left to right. `Int[]?` is an optional list;
        // `Int?[]` is a list whose elements are optional.
        loop {
            if self.at_punct(Punct::Question) {
                self.bump();
                let span = Span::new(start, self.span().end);
                ty = TypeExpr {
                    kind: TypeKind::Option(Box::new(ty)),
                    span,
                };
            } else if self.at_punct(Punct::LBracket) {
                self.bump();
                self.nesting += 1;
                self.skip_newlines();
                let length = if self.at_punct(Punct::RBracket) {
                    None
                } else {
                    let length_expr = self.parse_expr();
                    let length = match length_expr.kind {
                        ExprKind::Int(value) if value >= 0 => value as usize,
                        _ => {
                            self.error(
                                "P0007",
                                "array length must be an integer literal",
                                length_expr.span,
                            );
                            0
                        }
                    };
                    Some(length)
                };
                self.skip_newlines();
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RBracket);
                let kind = match length {
                    Some(length) => TypeKind::Array(Box::new(ty), length),
                    None => TypeKind::Path {
                        path: vec!["List".into()],
                        args: vec![ty],
                    },
                };
                ty = TypeExpr {
                    kind,
                    span: Span::new(start, self.span().end),
                };
            } else {
                break;
            }
        }
        ty
    }

    fn parse_type_args(&mut self) -> Vec<TypeExpr> {
        self.expect_punct(Punct::Lt);
        let mut args = Vec::new();
        self.nesting += 1;
        self.skip_newlines();
        while !self.at_punct(Punct::Gt) && !self.at_eof() {
            if matches!(self.kind(), TokenKind::Lifetime(_))
                || matches!(self.kind(), TokenKind::Int(_))
            {
                // Region and const arguments are parsed but not represented in
                // the type model yet.
                let token = self.bump();
                args.push(TypeExpr {
                    kind: TypeKind::Path {
                        path: vec![format!(
                            "const:{}",
                            self.source[token.span.start..token.span.end].trim()
                        )],
                        args: Vec::new(),
                    },
                    span: token.span,
                });
            } else {
                args.push(self.parse_type());
            }
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        // `List<List<Int>>` lexes the last two brackets as `>>`. Split it so
        // nested generic types parse like any other type argument.
        if self.at_punct(Punct::Shr) {
            let span = self.span();
            self.tokens[self.pos] = Token {
                kind: TokenKind::Punct(Punct::Gt),
                span,
            };
            self.tokens.insert(
                self.pos + 1,
                Token {
                    kind: TokenKind::Punct(Punct::Gt),
                    span,
                },
            );
        }
        self.expect_punct(Punct::Gt);
        args
    }

    fn parse_path(&mut self) -> Vec<String> {
        let mut path = Vec::new();
        let (first, _) = self.expect_ident();
        path.push(first);
        while self.at_punct(Punct::Dot)
            && matches!(self.peek_kind(1), TokenKind::Ident(_))
            && !matches!(self.peek_kind(2), TokenKind::Punct(Punct::LParen))
        {
            self.bump();
            let (segment, _) = self.expect_ident();
            path.push(segment);
        }
        path
    }

    // ------------------------------------------------------------------
    // Blocks and statements
    // ------------------------------------------------------------------

    fn parse_block(&mut self) -> Block {
        let start = self.span().start;
        self.expect_punct(Punct::LBrace);
        let mut statements = Vec::new();
        let mut tail = None;
        loop {
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) || self.at_eof() {
                break;
            }
            if self.at_punct(Punct::Semi) {
                self.bump();
                continue;
            }
            let before = self.pos;
            let stmt = self.parse_statement();
            if self.pos == before {
                self.bump();
                continue;
            }
            let is_expression = matches!(&stmt.kind, StmtKind::Expr(_));
            // A final expression, with or without a newline before `}`, is the
            // block value. An attributed expression stays a statement so its
            // attribute applies only to that line.
            let save = self.pos;
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) && is_expression && stmt.attributes.is_empty() {
                if let StmtKind::Expr(expr) = stmt.kind {
                    tail = Some(Box::new(expr));
                    continue;
                }
            }
            self.pos = save;
            if !matches!(self.kind(), TokenKind::Newline)
                && !self.at_punct(Punct::Semi)
                && !self.at_punct(Punct::RBrace)
                && !self.at_eof()
            {
                self.error(
                    "P0003",
                    format!(
                        "expected a new line after this statement, found {}",
                        self.describe()
                    ),
                    self.span(),
                );
                self.recover_to_terminator();
            } else if matches!(self.kind(), TokenKind::Newline) || self.at_punct(Punct::Semi) {
                self.bump();
            }
            statements.push(stmt);
        }
        let end = self.span().end;
        if !self.expect_punct(Punct::RBrace) {
            self.recover_to_terminator();
        }
        Block {
            attributes: Vec::new(),
            statements,
            tail,
            span: Span::new(start, end),
        }
    }

    fn parse_statement(&mut self) -> Stmt {
        let start = self.span().start;
        let attributes = self.parse_attributes();
        if !attributes.is_empty() && self.at_punct(Punct::LBrace) {
            let mut block = self.parse_block();
            block.attributes = attributes;
            let span = Span::new(start, self.span().end);
            return Stmt {
                attributes: Vec::new(),
                span,
                kind: StmtKind::Expr(Expr::new(ExprKind::Block(block), span)),
            };
        }
        if self.at_kw("let") || self.at_kw("var") {
            return self.parse_binding(attributes);
        }
        if self.at_kw("defer") {
            self.bump();
            let block = self.parse_block();
            return Stmt {
                attributes,
                span: Span::new(start, self.span().end),
                kind: StmtKind::Defer(block),
            };
        }
        if self.at_kw("region") {
            self.bump();
            let (name, _) = self.expect_ident();
            let block = self.parse_block();
            return Stmt {
                attributes,
                span: Span::new(start, self.span().end),
                kind: StmtKind::Region { name, block },
            };
        }
        if self.at_kw("scope") {
            self.bump();
            if matches!(self.kind(), TokenKind::Ident(_)) {
                self.bump();
            }
            let block = self.parse_block();
            return Stmt {
                attributes,
                span: Span::new(start, self.span().end),
                kind: StmtKind::Scope { block },
            };
        }
        // Label before a loop: `'outer: for ...`
        let mut label = None;
        if let TokenKind::Lifetime(name) = self.kind().clone() {
            if matches!(self.peek_kind(1), TokenKind::Punct(Punct::Colon)) {
                self.bump();
                self.bump();
                label = Some(name);
            }
        }
        let mut expr = self.parse_expr();
        if let Some(label) = label {
            match &mut expr.kind {
                ExprKind::For { label: slot, .. }
                | ExprKind::While { label: slot, .. }
                | ExprKind::Loop { label: slot, .. } => *slot = Some(label),
                _ => self.error("P0008", "a label must be followed by a loop", expr.span),
            }
        }
        let op = match self.kind() {
            TokenKind::Punct(Punct::Eq) => Some(AssignOp::Assign),
            TokenKind::Punct(Punct::PlusEq) => Some(AssignOp::Add),
            TokenKind::Punct(Punct::MinusEq) => Some(AssignOp::Sub),
            TokenKind::Punct(Punct::StarEq) => Some(AssignOp::Mul),
            TokenKind::Punct(Punct::SlashEq) => Some(AssignOp::Div),
            TokenKind::Punct(Punct::PercentEq) => Some(AssignOp::Rem),
            TokenKind::Punct(Punct::AmpEq) => Some(AssignOp::BitAnd),
            TokenKind::Punct(Punct::PipeEq) => Some(AssignOp::BitOr),
            TokenKind::Punct(Punct::CaretEq) => Some(AssignOp::BitXor),
            TokenKind::Punct(Punct::ShlEq) => Some(AssignOp::Shl),
            TokenKind::Punct(Punct::ShrEq) => Some(AssignOp::Shr),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            self.skip_newlines();
            let value = self.parse_expr();
            let span = Span::new(start, self.span().end);
            return Stmt {
                attributes,
                span,
                kind: StmtKind::Assign {
                    place: expr,
                    op,
                    value,
                },
            };
        }
        let span = expr.span;
        Stmt {
            attributes,
            span,
            kind: StmtKind::Expr(std::mem::replace(
                &mut expr,
                Expr::new(ExprKind::Int(0), span),
            )),
        }
    }

    fn parse_binding(&mut self, attributes: Vec<Attribute>) -> Stmt {
        let start = self.span().start;
        let mutable = self.at_kw("var");
        self.bump();
        if mutable {
            let (name, name_span) = self.expect_ident();
            let ty = if self.eat_punct(Punct::Colon) {
                Some(self.parse_type())
            } else {
                None
            };
            let value = if self.eat_punct(Punct::Eq) {
                self.skip_newlines();
                Some(self.parse_expr())
            } else {
                None
            };
            return Stmt {
                attributes,
                span: Span::new(start, self.span().end),
                kind: StmtKind::Var {
                    name,
                    name_span,
                    ty,
                    value,
                },
            };
        }
        let pattern = self.parse_pattern();
        let ty = if self.eat_punct(Punct::Colon) {
            Some(self.parse_type())
        } else {
            None
        };
        if !self.expect_punct(Punct::Eq) {
            self.recover_to_terminator();
        }
        self.skip_newlines();
        let value = self.parse_expr();
        Stmt {
            attributes,
            span: Span::new(start, self.span().end),
            kind: StmtKind::Let {
                pattern,
                ty,
                value,
                mutable: false,
            },
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    fn parse_expr(&mut self) -> Expr {
        self.parse_catch()
    }

    /// `x |> f` and `x |> obj.m(a)`.
    ///
    /// The piped value becomes the first argument. The right side must be a
    /// call, which keeps the grammar free of placeholders and partial
    /// application (SYNTAX-REDESIGN.md §7.6).
    fn parse_pipe(&mut self) -> Expr {
        // `|>` binds tighter than `catch` and looser than `??`.
        let mut expr = self.parse_coalesce();
        loop {
            self.soft();
            if !self.at_punct(Punct::PipeGt) {
                break;
            }
            self.bump();
            self.skip_newlines();
            let target_start = self.span().start;
            // `.m(a)` is a method on the piped value, so the value is the
            // receiver rather than an extra argument.
            if self.at_punct(Punct::Dot) {
                self.bump();
                let (name, _) = self.expect_ident();
                let args = if self.at_punct(Punct::LParen) {
                    self.parse_args()
                } else {
                    Vec::new()
                };
                let span = Span::new(expr.span.start, self.span().end);
                expr = Expr::new(
                    ExprKind::MethodCall {
                        receiver: Box::new(expr),
                        name,
                        args,
                    },
                    span,
                );
                continue;
            }
            let TokenKind::Ident(first) = self.kind().clone() else {
                self.error(
                    "P0021",
                    "the right side of `|>` must be a function or method call",
                    self.span(),
                );
                break;
            };
            self.bump();
            let mut path = vec![first];
            while self.at_punct(Punct::Dot)
                && matches!(self.peek_kind(1), TokenKind::Ident(_))
                && !matches!(self.peek_kind(2), TokenKind::Punct(Punct::LParen))
            {
                self.bump();
                let (segment, _) = self.expect_ident();
                path.push(segment);
            }
            // Method reference: `obj.m` passes the value as the receiver's
            // argument, so `x |> obj.m` is `obj.m(x)`.
            let receiver_is_value = path
                .first()
                .and_then(|name| name.chars().next())
                .map(|first| first.is_lowercase())
                .unwrap_or(false);
            if !self.at_punct(Punct::LParen) && path.len() >= 2 && receiver_is_value {
                let name = path.pop().unwrap_or_default();
                let receiver = Expr::new(
                    ExprKind::Path(path),
                    Span::new(target_start, self.span().end),
                );
                let span = Span::new(expr.span.start, self.span().end);
                expr = Expr::new(
                    ExprKind::MethodCall {
                        receiver: Box::new(receiver),
                        name,
                        args: vec![Arg {
                            name: None,
                            value: expr,
                        }],
                    },
                    span,
                );
                continue;
            }
            // Method form: `obj.m(a)`.
            if self.at_punct(Punct::Dot) && matches!(self.peek_kind(1), TokenKind::Ident(_)) {
                self.bump();
                let (name, _) = self.expect_ident();
                // A method reference `obj.m` takes the piped value as its
                // only argument; `obj.m(a)` adds the written arguments.
                let args = if self.at_punct(Punct::LParen) {
                    self.parse_args()
                } else {
                    Vec::new()
                };
                let receiver = Expr::new(
                    ExprKind::Path(path),
                    Span::new(target_start, self.span().end),
                );
                let expr_start = expr.span.start;
                let mut call_args = vec![Arg {
                    name: None,
                    value: expr,
                }];
                call_args.extend(args);
                let span = Span::new(expr_start, self.span().end);
                expr = Expr::new(
                    ExprKind::MethodCall {
                        receiver: Box::new(receiver),
                        name,
                        args: call_args,
                    },
                    span,
                );
                continue;
            }
            // `x |> f` and `x |> f(a)` are both calls of `f`.
            let args = if self.at_punct(Punct::LParen) {
                self.parse_args()
            } else {
                Vec::new()
            };
            let expr_start = expr.span.start;
            let mut call_args = vec![Arg {
                name: None,
                value: expr,
            }];
            call_args.extend(args);
            let span = Span::new(expr_start, self.span().end);
            expr = Expr::new(
                ExprKind::Call {
                    callee: Box::new(Expr::new(
                        ExprKind::Path(path),
                        Span::new(target_start, self.span().end),
                    )),
                    args: call_args,
                },
                span,
            );
        }
        expr
    }

    fn parse_catch(&mut self) -> Expr {
        let mut expr = self.parse_pipe();
        loop {
            if !self.at_kw("catch") {
                if self.next_nonspace_is_kw("catch") {
                    self.skip_newlines();
                } else {
                    break;
                }
            }
            let start = expr.span.start;
            self.bump();
            let binding = if self.at_punct(Punct::LParen) {
                self.bump();
                let (binding, _) = self.expect_ident();
                if self.eat_punct(Punct::Colon) {
                    let _ = self.parse_type();
                }
                self.expect_punct(Punct::RParen);
                binding
            } else {
                String::new()
            };
            let block = self.parse_block();
            let span = Span::new(start, self.span().end);
            expr = Expr::new(
                ExprKind::Catch {
                    expr: Box::new(expr),
                    binding,
                    block,
                },
                span,
            );
        }
        expr
    }

    fn parse_coalesce(&mut self) -> Expr {
        let expr = self.parse_or();
        self.soft();
        if self.at_punct(Punct::QuestionQuestion) {
            self.bump();
            self.skip_newlines();
            let right = self.parse_coalesce();
            let span = expr.span.join(right.span);
            return Expr::new(
                ExprKind::Binary {
                    op: BinOp::Coalesce,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }
        expr
    }

    fn parse_or(&mut self) -> Expr {
        let mut expr = self.parse_and();
        loop {
            self.soft();
            if self.at_punct(Punct::PipePipe) {
                self.bump();
                self.skip_newlines();
                let right = self.parse_and();
                let span = expr.span.join(right.span);
                expr = Expr::new(
                    ExprKind::Binary {
                        op: BinOp::Or,
                        left: Box::new(expr),
                        right: Box::new(right),
                    },
                    span,
                );
            } else {
                break;
            }
        }
        expr
    }

    fn parse_and(&mut self) -> Expr {
        let mut expr = self.parse_comparison();
        loop {
            self.soft();
            if self.at_punct(Punct::AmpAmp) {
                self.bump();
                self.skip_newlines();
                let right = self.parse_comparison();
                let span = expr.span.join(right.span);
                expr = Expr::new(
                    ExprKind::Binary {
                        op: BinOp::And,
                        left: Box::new(expr),
                        right: Box::new(right),
                    },
                    span,
                );
            } else {
                break;
            }
        }
        expr
    }

    fn parse_comparison(&mut self) -> Expr {
        let expr = self.parse_bitor();
        self.soft();
        let op = match self.kind() {
            TokenKind::Punct(Punct::EqEq) => Some(BinOp::Eq),
            TokenKind::Punct(Punct::NotEq) => Some(BinOp::NotEq),
            TokenKind::Punct(Punct::Lt) => Some(BinOp::Lt),
            TokenKind::Punct(Punct::LtEq) => Some(BinOp::LtEq),
            TokenKind::Punct(Punct::Gt) => Some(BinOp::Gt),
            TokenKind::Punct(Punct::GtEq) => Some(BinOp::GtEq),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            self.skip_newlines();
            let right = self.parse_bitor();
            let span = expr.span.join(right.span);
            let result = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
            // Comparisons are non-associative: `a < b < c` is an error.
            self.soft();
            if matches!(
                self.kind(),
                TokenKind::Punct(Punct::EqEq)
                    | TokenKind::Punct(Punct::NotEq)
                    | TokenKind::Punct(Punct::Lt)
                    | TokenKind::Punct(Punct::LtEq)
                    | TokenKind::Punct(Punct::Gt)
                    | TokenKind::Punct(Punct::GtEq)
            ) {
                self.error(
                    "P0009",
                    "comparison operators are not associative",
                    Span::new(self.span().start, self.span().end),
                );
                self.bump();
                let _ = self.parse_bitor();
            }
            return result;
        }
        expr
    }

    fn parse_bitor(&mut self) -> Expr {
        self.parse_binary(|p| p.parse_bitxor(), &[(Punct::Pipe, BinOp::BitOr)])
    }

    fn parse_bitxor(&mut self) -> Expr {
        self.parse_binary(|p| p.parse_bitand(), &[(Punct::Caret, BinOp::BitXor)])
    }

    fn parse_bitand(&mut self) -> Expr {
        self.parse_binary(|p| p.parse_shift(), &[(Punct::Amp, BinOp::BitAnd)])
    }

    fn parse_binary(
        &mut self,
        mut next: impl FnMut(&mut Self) -> Expr,
        operators: &[(Punct, BinOp)],
    ) -> Expr {
        let mut expr = next(self);
        loop {
            self.soft();
            let mut found = None;
            for (punct, op) in operators {
                if self.at_punct(*punct) {
                    found = Some(*op);
                    break;
                }
            }
            let Some(op) = found else { break };
            self.bump();
            self.skip_newlines();
            let right = next(self);
            let span = expr.span.join(right.span);
            expr = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }
        expr
    }

    fn parse_shift(&mut self) -> Expr {
        let mut expr = self.parse_range();
        loop {
            self.soft();
            let op = if self.at_punct(Punct::Shl) {
                Some(BinOp::Shl)
            } else if self.at_punct(Punct::Shr) {
                Some(BinOp::Shr)
            } else {
                None
            };
            let Some(op) = op else { break };
            self.bump();
            self.skip_newlines();
            let right = self.parse_range();
            let span = expr.span.join(right.span);
            expr = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }
        expr
    }

    fn parse_range(&mut self) -> Expr {
        let expr = self.parse_additive();
        self.soft();
        // `a..b` is exclusive, `a..=b` is inclusive. `a..<b` is kept as an
        // accepted v0.1 spelling of the exclusive form.
        let inclusive = if self.at_punct(Punct::DotDotLess) {
            false
        } else if self.at_punct(Punct::DotDotEq) {
            true
        } else if self.at_punct(Punct::Dot)
            && matches!(self.peek_kind(1), TokenKind::Punct(Punct::Dot))
        {
            self.bump();
            false
        } else {
            return expr;
        };
        self.bump();
        self.skip_newlines();
        let end = self.parse_additive();
        let span = expr.span.join(end.span);
        Expr::new(
            ExprKind::Range {
                start: Box::new(expr),
                end: Box::new(end),
                inclusive,
            },
            span,
        )
    }

    fn parse_additive(&mut self) -> Expr {
        self.parse_binary(
            |p| p.parse_multiplicative(),
            &[(Punct::Plus, BinOp::Add), (Punct::Minus, BinOp::Sub)],
        )
    }

    fn parse_multiplicative(&mut self) -> Expr {
        self.parse_binary(
            |p| p.parse_cast(),
            &[
                (Punct::Star, BinOp::Mul),
                (Punct::Slash, BinOp::Div),
                (Punct::Percent, BinOp::Rem),
            ],
        )
    }

    fn parse_cast(&mut self) -> Expr {
        let mut expr = self.parse_unary();
        loop {
            self.soft();
            if !self.eat_kw("as") {
                break;
            }
            let ty = self.parse_type();
            let span = expr.span.join(ty.span);
            expr = Expr::new(
                ExprKind::Cast {
                    expr: Box::new(expr),
                    ty,
                },
                span,
            );
        }
        expr
    }

    fn parse_unary(&mut self) -> Expr {
        self.soft();
        let start = self.span().start;
        let op = match self.kind() {
            TokenKind::Punct(Punct::Minus) => Some(UnOp::Neg),
            TokenKind::Punct(Punct::Bang) => Some(UnOp::Not),
            TokenKind::Punct(Punct::Tilde) => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            self.skip_newlines();
            let expr = self.parse_unary();
            let span = Span::new(start, expr.span.end);
            return Expr::new(
                ExprKind::Unary {
                    op,
                    expr: Box::new(expr),
                },
                span,
            );
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Expr {
        let mut expr = self.parse_primary();
        loop {
            self.soft();
            if self.at_punct(Punct::LParen) {
                let args = self.parse_args();
                let span = expr.span.join(self.span());
                expr = Expr::new(
                    ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    span,
                );
                continue;
            }
            if self.at_punct(Punct::LBracket) {
                self.bump();
                self.nesting += 1;
                self.skip_newlines();
                let index = self.parse_expr();
                if self.eat_punct(Punct::Comma) {
                    self.error(
                        "P0010",
                        "multi-dimensional indexing is not implemented yet",
                        self.span(),
                    );
                    while !self.at_punct(Punct::RBracket) && !self.at_eof() {
                        self.bump();
                    }
                }
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RBracket);
                let span = expr.span.join(self.span());
                expr = Expr::new(
                    ExprKind::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    },
                    span,
                );
                continue;
            }
            if (self.at_punct(Punct::Dot)
                && !matches!(self.peek_kind(1), TokenKind::Punct(Punct::Dot)))
                || (matches!(self.kind(), TokenKind::Newline)
                    && self.dot_on_next_line(expr.span.start))
            {
                if matches!(self.kind(), TokenKind::Newline) {
                    self.skip_newlines();
                }
                self.bump(); // .
                let (name, _) = self.expect_ident();
                let args = if self.at_punct(Punct::LParen) {
                    Some(self.parse_args())
                } else {
                    None
                };
                let span = expr.span.join(self.span());
                expr = if let Some(args) = args {
                    Expr::new(
                        ExprKind::MethodCall {
                            receiver: Box::new(expr),
                            name,
                            args,
                        },
                        span,
                    )
                } else {
                    Expr::new(
                        ExprKind::Field {
                            base: Box::new(expr),
                            name,
                        },
                        span,
                    )
                };
                continue;
            }
            if self.at_punct(Punct::Question) {
                self.bump();
                let span = expr.span.join(self.span());
                expr = Expr::new(ExprKind::Try(Box::new(expr)), span);
                continue;
            }
            break;
        }
        expr
    }

    /// A line that starts with `.` continues the previous expression only when
    /// it is indented deeper than the line the expression started on. This is
    /// what keeps a match arm starting with `.Variant` from being read as a
    /// field access on the previous arm's body (spec 01 §1.1 rule 2 and §1.8).
    fn dot_on_next_line(&self, expr_start: usize) -> bool {
        let mut index = self.pos;
        while matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::Newline)
        ) {
            index += 1;
        }
        let Some(token) = self.tokens.get(index) else {
            return false;
        };
        if !token.same_punct(Punct::Dot) {
            return false;
        }
        self.indent_at(token.span.start) > self.indent_at(expr_start)
    }

    fn indent_at(&self, offset: usize) -> usize {
        let offset = offset.min(self.source.len());
        let line_start = self.source[..offset]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        self.source[line_start..offset]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .map(|ch| if ch == '\t' { 4 } else { 1 })
            .sum()
    }

    fn parse_args(&mut self) -> Vec<Arg> {
        self.expect_punct(Punct::LParen);
        self.nesting += 1;
        let mut args = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RParen) && !self.at_eof() {
            let name = if matches!(self.kind(), TokenKind::Ident(_))
                && matches!(self.peek_kind(1), TokenKind::Punct(Punct::Colon))
            {
                let (name, _) = self.expect_ident();
                self.bump(); // :
                Some(name)
            } else {
                None
            };
            let value = self.parse_expr();
            args.push(Arg { name, value });
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RParen);
        args
    }

    fn parse_primary(&mut self) -> Expr {
        self.soft();
        let start = self.span().start;
        let kind = match self.kind().clone() {
            TokenKind::Int(value) => {
                self.bump();
                ExprKind::Int(value)
            }
            TokenKind::Float(value) => {
                self.bump();
                ExprKind::Float(value)
            }
            TokenKind::Text(raw) => {
                let span = self.span();
                self.bump();
                return self.text_expr(&raw, span);
            }
            TokenKind::RawText(raw) => {
                let span = self.span();
                self.bump();
                return Expr::new(ExprKind::Text(vec![TextPart::Literal(raw)]), span);
            }
            TokenKind::Char(ch) => {
                self.bump();
                ExprKind::Char(ch)
            }
            TokenKind::Bytes(bytes) => {
                self.bump();
                ExprKind::Bytes(bytes)
            }
            TokenKind::Ident(name) => {
                return self.parse_ident_primary(name, start);
            }
            TokenKind::Punct(Punct::Dot) => {
                self.bump();
                let (variant, _) = self.expect_ident();
                let args = if self.at_punct(Punct::LParen) {
                    self.parse_positional_args()
                } else {
                    Vec::new()
                };
                ExprKind::Variant {
                    name: variant,
                    args,
                }
            }
            TokenKind::Punct(Punct::LParen) => {
                self.bump();
                self.nesting += 1;
                self.skip_newlines();
                if self.eat_punct(Punct::RParen) {
                    self.nesting = self.nesting.saturating_sub(1);
                    ExprKind::Tuple(Vec::new())
                } else {
                    let first = self.parse_expr();
                    self.skip_newlines();
                    if self.eat_punct(Punct::Comma) {
                        let mut items = vec![first];
                        self.skip_newlines();
                        while !self.at_punct(Punct::RParen) && !self.at_eof() {
                            items.push(self.parse_expr());
                            self.skip_newlines();
                            if !self.eat_punct(Punct::Comma) {
                                break;
                            }
                            self.skip_newlines();
                        }
                        self.nesting = self.nesting.saturating_sub(1);
                        self.expect_punct(Punct::RParen);
                        ExprKind::Tuple(items)
                    } else {
                        self.nesting = self.nesting.saturating_sub(1);
                        self.expect_punct(Punct::RParen);
                        return first;
                    }
                }
            }
            TokenKind::Punct(Punct::LBracket) => {
                self.bump();
                self.nesting += 1;
                self.skip_newlines();
                let mut items = Vec::new();
                if !self.at_punct(Punct::RBracket) {
                    let first = self.parse_expr();
                    if self.eat_punct(Punct::Semi) {
                        self.skip_newlines();
                        let count = self.parse_expr();
                        self.nesting = self.nesting.saturating_sub(1);
                        self.expect_punct(Punct::RBracket);
                        let ExprKind::Int(count) = count.kind else {
                            self.error(
                                "P0011",
                                "array repeat count must be an integer literal",
                                count.span,
                            );
                            return Expr::new(
                                ExprKind::Array(Vec::new()),
                                Span::new(start, self.span().end),
                            );
                        };
                        let span = Span::new(start, self.span().end);
                        let mut items = Vec::new();
                        for _ in 0..count.max(0) {
                            items.push(first.clone());
                        }
                        return Expr::new(ExprKind::Array(items), span);
                    }
                    items.push(first);
                    self.skip_newlines();
                    while self.eat_punct(Punct::Comma) {
                        self.skip_newlines();
                        if self.at_punct(Punct::RBracket) {
                            break;
                        }
                        items.push(self.parse_expr());
                        self.skip_newlines();
                    }
                }
                self.nesting = self.nesting.saturating_sub(1);
                self.expect_punct(Punct::RBracket);
                ExprKind::Array(items)
            }
            TokenKind::Punct(Punct::LBrace) if self.looks_like_object_literal() => {
                return self.parse_object_literal();
            }
            TokenKind::Punct(Punct::LBrace) => {
                let block = self.parse_block();
                ExprKind::Block(block)
            }
            TokenKind::Punct(Punct::PipePipe) => {
                self.bump();
                let body = self.parse_closure_body();
                ExprKind::Closure {
                    params: Vec::new(),
                    ret: None,
                    body: Box::new(body),
                    is_move: false,
                }
            }
            TokenKind::Punct(Punct::Pipe) => return self.parse_closure(false),
            TokenKind::Punct(Punct::Question) => {
                self.error("P0012", "expected an expression, found `?`", self.span());
                self.bump();
                return Expr::new(
                    ExprKind::Tuple(Vec::new()),
                    Span::new(start, self.span().end),
                );
            }
            other => {
                self.error(
                    "P0013",
                    format!("expected an expression, found {}", self.describe()),
                    self.span(),
                );
                if !matches!(other, TokenKind::Eof) {
                    self.bump();
                }
                return Expr::new(
                    ExprKind::Tuple(Vec::new()),
                    Span::new(start, self.span().end),
                );
            }
        };
        Expr::new(kind, Span::new(start, self.span().end))
    }

    fn parse_ident_primary(&mut self, name: String, start: usize) -> Expr {
        if name == "map" && matches!(self.peek_kind(1), TokenKind::Punct(Punct::LBrace)) {
            return self.parse_map_literal(start);
        }
        match name.as_str() {
            "true" => {
                self.bump();
                return Expr::new(ExprKind::Bool(true), Span::new(start, self.span().end));
            }
            "false" => {
                self.bump();
                return Expr::new(ExprKind::Bool(false), Span::new(start, self.span().end));
            }
            "if" => return self.parse_if(),
            "match" => return self.parse_match(),
            "while" => return self.parse_while(None),
            "for" => return self.parse_for(None),
            "loop" => {
                self.bump();
                let block = self.parse_block();
                return Expr::new(
                    ExprKind::Loop { label: None, block },
                    Span::new(start, self.span().end),
                );
            }
            "return" => {
                self.bump();
                let value = if self.at_terminator() {
                    None
                } else {
                    Some(Box::new(self.parse_expr()))
                };
                return Expr::new(ExprKind::Return(value), Span::new(start, self.span().end));
            }
            "throw" => {
                self.bump();
                let value = self.parse_expr();
                return Expr::new(
                    ExprKind::Throw(Box::new(value)),
                    Span::new(start, self.span().end),
                );
            }
            "break" => {
                self.bump();
                let label = if let TokenKind::Lifetime(label) = self.kind().clone() {
                    self.bump();
                    Some(label)
                } else {
                    None
                };
                let value = if self.at_terminator() || self.at_punct(Punct::FatArrow) {
                    None
                } else {
                    Some(Box::new(self.parse_expr()))
                };
                return Expr::new(
                    ExprKind::Break { label, value },
                    Span::new(start, self.span().end),
                );
            }
            "continue" => {
                self.bump();
                let label = if let TokenKind::Lifetime(label) = self.kind().clone() {
                    self.bump();
                    Some(label)
                } else {
                    None
                };
                return Expr::new(
                    ExprKind::Continue { label },
                    Span::new(start, self.span().end),
                );
            }
            "unsafe" => {
                self.bump();
                let block = self.parse_block();
                return Expr::new(ExprKind::Unsafe(block), Span::new(start, self.span().end));
            }
            "scope" => {
                self.bump();
                if matches!(self.kind(), TokenKind::Ident(_)) {
                    self.bump();
                }
                let block = self.parse_block();
                return Expr::new(ExprKind::Block(block), Span::new(start, self.span().end));
            }
            "region" => {
                self.bump();
                let _ = self.expect_ident();
                let block = self.parse_block();
                return Expr::new(ExprKind::Block(block), Span::new(start, self.span().end));
            }
            "move" => {
                self.bump();
                if self.at_punct(Punct::PipePipe) || self.at_punct(Punct::Pipe) {
                    return self.parse_closure(true);
                }
                self.error("P0014", "`move` must be followed by a closure", self.span());
                return Expr::new(
                    ExprKind::Tuple(Vec::new()),
                    Span::new(start, self.span().end),
                );
            }
            _ => {}
        }
        // A path. Only an upper-case first segment, or the standard-library
        // root `std`, can continue with `.` in expression position;
        // `user.name` is field access, not a path.
        let mut path = vec![name];
        self.bump();
        if path[0].chars().next().is_some_and(char::is_uppercase) || path[0] == "std" {
            while self.at_punct(Punct::Dot) && matches!(self.peek_kind(1), TokenKind::Ident(_)) {
                self.bump();
                let (segment, _) = self.expect_ident();
                let is_json_null = path.len() == 1 && path[0] == "Json" && segment == "Null";
                path.push(segment);
                if is_json_null {
                    break;
                }
            }
        }
        if self.at_punct(Punct::LBrace) && self.looks_like_struct_literal() {
            let fields = self.parse_struct_literal_fields();
            let span = Span::new(start, self.span().end);
            return Expr::new(ExprKind::StructLit { path, fields }, span);
        }
        // `Json.decode<User>(text)`: explicit type arguments are allowed only
        // on a call whose path starts with a type name, so a comparison such as
        // `a < b` can never be read as a type argument list.
        if self.at_punct(Punct::Lt) && path[0].chars().next().is_some_and(char::is_uppercase) {
            let save_pos = self.pos;
            let save_diag = self.diagnostics.len();
            let save_nesting = self.nesting;
            let type_args = self.parse_type_args();
            if self.at_punct(Punct::LParen) {
                let args = self.parse_args();
                let span = Span::new(start, self.span().end);
                return Expr::new(
                    ExprKind::GenericCall {
                        path,
                        type_args,
                        args,
                    },
                    span,
                );
            }
            self.pos = save_pos;
            self.diagnostics.truncate(save_diag);
            self.nesting = save_nesting;
        }
        let span = Span::new(start, self.span().end);
        Expr::new(ExprKind::Path(path), span)
    }

    /// `{ name: "Ada", age: 36 }`, or `{}` when the context supplies a type.
    fn looks_like_object_literal(&self) -> bool {
        if !self.at_punct(Punct::LBrace) {
            return false;
        }
        let mut lookahead = 1;
        while matches!(self.peek_kind(lookahead), TokenKind::Newline) {
            lookahead += 1;
        }
        match self.peek_kind(lookahead) {
            TokenKind::Punct(Punct::RBrace) => true,
            TokenKind::Text(_) => matches!(
                self.peek_kind(lookahead + 1),
                TokenKind::Punct(Punct::Colon)
            ),
            // A bare name starts a field when `:` follows, or when the name is
            // followed by `,` or `}` (field shorthand).
            TokenKind::Ident(_) => matches!(
                self.peek_kind(lookahead + 1),
                TokenKind::Punct(Punct::Colon)
                    | TokenKind::Punct(Punct::Comma)
                    | TokenKind::Punct(Punct::RBrace)
            ),
            _ => false,
        }
    }

    fn parse_object_literal(&mut self) -> Expr {
        let start = self.span().start;
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut fields = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RBrace) && !self.at_eof() {
            let (key, bare) = match self.kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    (name, true)
                }
                TokenKind::Text(raw) => {
                    self.bump();
                    (raw, false)
                }
                _ => {
                    self.error(
                        "P0022",
                        "an object key must be a name or a string",
                        self.span(),
                    );
                    self.recover_to_terminator();
                    break;
                }
            };
            // `{ name, age }` is shorthand for `{ name: name, age: age }`.
            // A quoted key always needs `:`; `{ "name" }` is not a field.
            let value = if self.eat_punct(Punct::Colon) {
                self.skip_newlines();
                self.parse_expr()
            } else if bare {
                Expr::new(ExprKind::Path(vec![key.clone()]), self.span())
            } else {
                self.error(
                    "P0024",
                    "a quoted object key needs `: value`; only a bare name can be shorthand",
                    self.span(),
                );
                self.recover_to_terminator();
                break;
            };
            fields.push((key, value));
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        Expr::new(ExprKind::Object(fields), Span::new(start, self.span().end))
    }

    /// `map { "ada": 36 }`, or `map {}` with an expected type.
    fn parse_map_literal(&mut self, start: usize) -> Expr {
        self.bump(); // map
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut entries = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RBrace) && !self.at_eof() {
            self.skip_newlines();
            let key = self.parse_primary();
            if !matches!(key.kind, ExprKind::Text(_) | ExprKind::Int(_)) {
                self.error(
                    "P0023",
                    "a map key must be a text literal or an integer literal",
                    key.span,
                );
            }
            self.expect_punct(Punct::Colon);
            self.skip_newlines();
            let value = self.parse_expr();
            entries.push((key, value));
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        Expr::new(ExprKind::MapLit(entries), Span::new(start, self.span().end))
    }

    fn looks_like_struct_literal(&self) -> bool {
        if !self.at_punct(Punct::LBrace) {
            return false;
        }
        if matches!(self.peek_kind(1), TokenKind::Punct(Punct::RBrace)) {
            return true;
        }
        if !matches!(self.peek_kind(1), TokenKind::Ident(_)) {
            return false;
        }
        matches!(
            self.peek_kind(2),
            TokenKind::Punct(Punct::Colon)
                | TokenKind::Punct(Punct::Comma)
                | TokenKind::Punct(Punct::RBrace)
        )
    }

    fn parse_struct_literal_fields(&mut self) -> Vec<(String, Expr)> {
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut fields = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RBrace) && !self.at_eof() {
            let (name, _) = self.expect_ident();
            let value = if self.eat_punct(Punct::Colon) {
                self.parse_expr()
            } else {
                Expr::new(ExprKind::Path(vec![name.clone()]), self.span())
            };
            fields.push((name, value));
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        fields
    }

    fn parse_positional_args(&mut self) -> Vec<Expr> {
        self.expect_punct(Punct::LParen);
        self.nesting += 1;
        let mut args = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::RParen) && !self.at_eof() {
            args.push(self.parse_expr());
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RParen);
        args
    }

    fn parse_closure(&mut self, is_move: bool) -> Expr {
        let start = self.span().start;
        self.expect_punct(Punct::Pipe);
        self.nesting += 1;
        let mut params = Vec::new();
        self.skip_newlines();
        while !self.at_punct(Punct::Pipe) && !self.at_eof() {
            let (name, name_span) = self.expect_ident();
            let ty = if self.eat_punct(Punct::Colon) {
                self.parse_type()
            } else {
                TypeExpr {
                    kind: TypeKind::Path {
                        path: vec!["<infer>".into()],
                        args: Vec::new(),
                    },
                    span: name_span,
                }
            };
            params.push(Param {
                name,
                name_span,
                ty,
                mode: ParamMode::Value,
                default: None,
                variadic: false,
            });
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::Pipe);
        let ret = if self.eat_punct(Punct::Arrow) {
            Some(self.parse_type())
        } else {
            None
        };
        let body = self.parse_closure_body();
        Expr::new(
            ExprKind::Closure {
                params,
                ret,
                body: Box::new(body),
                is_move,
            },
            Span::new(start, self.span().end),
        )
    }

    fn parse_closure_body(&mut self) -> Expr {
        if self.at_punct(Punct::LBrace) {
            let start = self.span().start;
            let block = self.parse_block();
            Expr::new(ExprKind::Block(block), Span::new(start, self.span().end))
        } else {
            self.parse_expr()
        }
    }

    fn parse_if(&mut self) -> Expr {
        let start = self.span().start;
        self.bump(); // if
        if self.eat_kw("let") {
            let pattern = self.parse_pattern();
            self.expect_punct(Punct::Eq);
            let value = self.parse_expr();
            self.skip_newlines();
            let then_block = self.parse_block();
            let else_branch = self.parse_else();
            return Expr::new(
                ExprKind::IfLet {
                    pattern,
                    value: Box::new(value),
                    then_block,
                    else_branch,
                },
                Span::new(start, self.span().end),
            );
        }
        let cond = self.parse_expr();
        self.skip_newlines();
        let then_block = self.parse_block();
        let else_branch = self.parse_else();
        Expr::new(
            ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_branch,
            },
            Span::new(start, self.span().end),
        )
    }

    fn parse_else(&mut self) -> Option<Box<Expr>> {
        let save = self.pos;
        self.skip_newlines();
        if !self.at_kw("else") {
            self.pos = save;
            return None;
        }
        self.bump();
        self.skip_newlines();
        if self.at_kw("if") {
            Some(Box::new(self.parse_if()))
        } else if self.at_punct(Punct::LBrace) {
            let start = self.span().start;
            let block = self.parse_block();
            Some(Box::new(Expr::new(
                ExprKind::Block(block),
                Span::new(start, self.span().end),
            )))
        } else {
            self.error(
                "P0015",
                "expected `if` or a block after `else`",
                self.span(),
            );
            None
        }
    }

    fn parse_while(&mut self, label: Option<String>) -> Expr {
        let start = self.span().start;
        self.bump(); // while
        let cond = self.parse_expr();
        self.skip_newlines();
        let body = self.parse_block();
        Expr::new(
            ExprKind::While {
                label,
                cond: Box::new(cond),
                body,
            },
            Span::new(start, self.span().end),
        )
    }

    fn parse_for(&mut self, label: Option<String>) -> Expr {
        let start = self.span().start;
        self.bump(); // for
        let mutable = self.eat_kw("mut");
        let pattern = self.parse_pattern();
        if !self.eat_kw("in") {
            self.error("P0016", "expected `in` in a `for` loop", self.span());
        }
        let iter = self.parse_expr();
        self.skip_newlines();
        let body = self.parse_block();
        Expr::new(
            ExprKind::For {
                label,
                mutable,
                pattern,
                iter: Box::new(iter),
                body,
            },
            Span::new(start, self.span().end),
        )
    }

    fn parse_match(&mut self) -> Expr {
        let start = self.span().start;
        self.bump(); // match
        let scrutinee = self.parse_expr();
        self.skip_newlines();
        self.expect_punct(Punct::LBrace);
        let mut arms = Vec::new();
        loop {
            self.skip_newlines();
            if self.at_punct(Punct::RBrace) || self.at_eof() {
                break;
            }
            let arm_start = self.span().start;
            let pattern = self.parse_pattern();
            let guard = if self.eat_kw("if") {
                Some(self.parse_expr())
            } else {
                None
            };
            if !self.expect_punct(Punct::FatArrow) {
                self.recover_to_terminator();
                continue;
            }
            self.skip_newlines();
            let body = self.parse_expr();
            arms.push(MatchArm {
                pattern,
                guard,
                body,
                span: Span::new(arm_start, self.span().end),
            });
            self.skip_newlines();
            let _ = self.eat_punct(Punct::Comma);
        }
        self.expect_punct(Punct::RBrace);
        Expr::new(
            ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            Span::new(start, self.span().end),
        )
    }

    // ------------------------------------------------------------------
    // Patterns
    // ------------------------------------------------------------------

    fn parse_pattern(&mut self) -> Pattern {
        self.soft();
        let start = self.span().start;
        let pattern = if self.at_punct(Punct::LBrace) {
            // Not a pattern; recover.
            self.error("P0017", "expected a pattern", self.span());
            Pattern {
                kind: PatternKind::Wildcard,
                span: self.span(),
            }
        } else if let TokenKind::Punct(Punct::Minus) = self.kind() {
            self.bump();
            let literal = self.parse_pattern_literal(true);
            let pattern = Pattern {
                kind: PatternKind::Literal(literal),
                span: Span::new(start, self.span().end),
            };
            self.parse_range_suffix(pattern)
        } else if let Some(literal) = self.try_pattern_literal() {
            let pattern = Pattern {
                kind: PatternKind::Literal(literal),
                span: Span::new(start, self.span().end),
            };
            self.parse_range_suffix(pattern)
        } else if self.at_punct(Punct::Dot) {
            self.bump();
            let (variant, _) = self.expect_ident();
            let (fields, named, has_parens, has_braces) = self.parse_pattern_payload();
            Pattern {
                kind: PatternKind::Enum {
                    path: None,
                    variant,
                    fields,
                    named,
                    has_parens,
                    has_braces,
                },
                span: Span::new(start, self.span().end),
            }
        } else if self.at_punct(Punct::LParen) {
            self.bump();
            self.nesting += 1;
            let mut items = Vec::new();
            self.skip_newlines();
            while !self.at_punct(Punct::RParen) && !self.at_eof() {
                items.push(self.parse_pattern());
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                self.skip_newlines();
            }
            self.nesting = self.nesting.saturating_sub(1);
            self.expect_punct(Punct::RParen);
            Pattern {
                kind: PatternKind::Tuple(items),
                span: Span::new(start, self.span().end),
            }
        } else if self.at_punct(Punct::LBracket) {
            self.error(
                "P0018",
                "slice patterns are parsed but not implemented yet",
                self.span(),
            );
            let mut depth = 0;
            while !self.at_eof() {
                if self.at_punct(Punct::LBracket) {
                    depth += 1;
                } else if self.at_punct(Punct::RBracket) {
                    depth -= 1;
                    if depth == 0 {
                        self.bump();
                        break;
                    }
                }
                self.bump();
            }
            Pattern {
                kind: PatternKind::Wildcard,
                span: Span::new(start, self.span().end),
            }
        } else if self.at_punct(Punct::Amp) {
            // Views in patterns are not implemented.
            self.bump();
            self.parse_pattern()
        } else if let TokenKind::Ident(name) = self.kind().clone() {
            if name == "_" {
                self.bump();
                Pattern {
                    kind: PatternKind::Wildcard,
                    span: Span::new(start, self.span().end),
                }
            } else if name.chars().next().is_some_and(char::is_uppercase) {
                // Path pattern: `Type.Variant(...)`, `Type { .. }`, or a
                // single-variant newtype pattern.
                self.bump();
                let mut path = vec![name];
                while self.at_punct(Punct::Dot) && matches!(self.peek_kind(1), TokenKind::Ident(_))
                {
                    self.bump();
                    let (segment, _) = self.expect_ident();
                    path.push(segment);
                }
                if self.at_punct(Punct::LBrace) {
                    let (fields, rest) = self.parse_struct_pattern_fields();
                    Pattern {
                        kind: PatternKind::Struct { path, fields, rest },
                        span: Span::new(start, self.span().end),
                    }
                } else if self.at_punct(Punct::LParen) {
                    self.bump();
                    self.nesting += 1;
                    let mut fields = Vec::new();
                    self.skip_newlines();
                    while !self.at_punct(Punct::RParen) && !self.at_eof() {
                        fields.push(self.parse_pattern());
                        if !self.eat_punct(Punct::Comma) {
                            break;
                        }
                        self.skip_newlines();
                    }
                    self.nesting = self.nesting.saturating_sub(1);
                    self.expect_punct(Punct::RParen);
                    Pattern {
                        kind: PatternKind::Enum {
                            path: Some(path),
                            variant: String::new(),
                            fields,
                            named: Vec::new(),
                            has_parens: true,
                            has_braces: false,
                        },
                        span: Span::new(start, self.span().end),
                    }
                } else if path.len() >= 2 {
                    let variant = path.pop().unwrap_or_default();
                    Pattern {
                        kind: PatternKind::Enum {
                            path: Some(path),
                            variant,
                            fields: Vec::new(),
                            named: Vec::new(),
                            has_parens: false,
                            has_braces: false,
                        },
                        span: Span::new(start, self.span().end),
                    }
                } else {
                    Pattern {
                        kind: PatternKind::Binding {
                            name: path.join("."),
                            sub: None,
                        },
                        span: Span::new(start, self.span().end),
                    }
                }
            } else {
                self.bump();
                let sub = if self.eat_punct(Punct::At) {
                    Some(Box::new(self.parse_pattern()))
                } else {
                    None
                };
                Pattern {
                    kind: PatternKind::Binding { name, sub },
                    span: Span::new(start, self.span().end),
                }
            }
        } else {
            self.error(
                "P0019",
                format!("expected a pattern, found {}", self.describe()),
                self.span(),
            );
            if !self.at_eof() {
                self.bump();
            }
            Pattern {
                kind: PatternKind::Wildcard,
                span: Span::new(start, self.span().end),
            }
        };
        self.skip_guard_noise();
        pattern
    }

    fn skip_guard_noise(&mut self) {
        // `if` guards are parsed by the match arm; nothing to do here.
    }

    fn parse_range_suffix(&mut self, start_pattern: Pattern) -> Pattern {
        self.soft();
        let inclusive = if self.at_punct(Punct::DotDotLess) {
            false
        } else if self.at_punct(Punct::DotDotEq) {
            true
        } else {
            return start_pattern;
        };
        let span_start = start_pattern.span.start;
        self.bump();
        self.soft();
        let end = self.parse_pattern_literal(false);
        let PatternKind::Literal(start_literal) = start_pattern.kind else {
            return start_pattern;
        };
        Pattern {
            kind: PatternKind::Range {
                start: start_literal,
                end,
                inclusive,
            },
            span: Span::new(span_start, self.span().end),
        }
    }

    fn try_pattern_literal(&mut self) -> Option<PatternLiteral> {
        match self.kind().clone() {
            TokenKind::Int(value) => {
                self.bump();
                Some(PatternLiteral::Int(value))
            }
            TokenKind::Float(value) => {
                self.bump();
                Some(PatternLiteral::Float(value))
            }
            TokenKind::Text(raw) => {
                self.bump();
                Some(PatternLiteral::Text(decode_simple_text(&raw)))
            }
            TokenKind::RawText(raw) => {
                self.bump();
                Some(PatternLiteral::Text(raw))
            }
            TokenKind::Char(ch) => {
                self.bump();
                Some(PatternLiteral::Char(ch))
            }
            TokenKind::Ident(name) if name == "true" => {
                self.bump();
                Some(PatternLiteral::Bool(true))
            }
            TokenKind::Ident(name) if name == "false" => {
                self.bump();
                Some(PatternLiteral::Bool(false))
            }
            _ => None,
        }
    }

    fn parse_pattern_literal(&mut self, negative: bool) -> PatternLiteral {
        let literal = self.try_pattern_literal().unwrap_or(PatternLiteral::Int(0));
        if !negative {
            return literal;
        }
        match literal {
            PatternLiteral::Int(value) => PatternLiteral::Int(-value),
            PatternLiteral::Float(value) => PatternLiteral::Float(-value),
            other => other,
        }
    }

    fn parse_pattern_payload(&mut self) -> (Vec<Pattern>, Vec<(String, Pattern)>, bool, bool) {
        if self.at_punct(Punct::LParen) {
            self.bump();
            self.nesting += 1;
            let mut fields = Vec::new();
            self.skip_newlines();
            while !self.at_punct(Punct::RParen) && !self.at_eof() {
                fields.push(self.parse_pattern());
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                self.skip_newlines();
            }
            self.nesting = self.nesting.saturating_sub(1);
            self.expect_punct(Punct::RParen);
            (fields, Vec::new(), true, false)
        } else if self.at_punct(Punct::LBrace) {
            let (fields, _) = self.parse_struct_pattern_fields();
            (Vec::new(), fields, false, true)
        } else {
            (Vec::new(), Vec::new(), false, false)
        }
    }

    fn parse_struct_pattern_fields(&mut self) -> (Vec<(String, Pattern)>, bool) {
        self.expect_punct(Punct::LBrace);
        self.nesting += 1;
        let mut fields = Vec::new();
        let mut rest = false;
        self.skip_newlines();
        while !self.at_punct(Punct::RBrace) && !self.at_eof() {
            if self.at_punct(Punct::Dot) {
                // `..` rest marker.
                self.bump();
                if self.at_punct(Punct::Dot) {
                    self.bump();
                }
                rest = true;
                self.skip_newlines();
                let _ = self.eat_punct(Punct::Comma);
                continue;
            }
            let (name, name_span) = self.expect_ident();
            let pattern = if self.eat_punct(Punct::Colon) {
                self.parse_pattern()
            } else {
                Pattern {
                    kind: PatternKind::Binding {
                        name: name.clone(),
                        sub: None,
                    },
                    span: name_span,
                }
            };
            fields.push((name, pattern));
            self.skip_newlines();
            if !self.eat_punct(Punct::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.nesting = self.nesting.saturating_sub(1);
        self.expect_punct(Punct::RBrace);
        (fields, rest)
    }

    // ------------------------------------------------------------------
    // Text literals
    // ------------------------------------------------------------------

    fn text_expr(&mut self, raw: &str, span: Span) -> Expr {
        let parts = self.parse_text_parts(raw, span);
        Expr::new(ExprKind::Text(parts), span)
    }

    fn parse_text_parts(&mut self, raw: &str, span: Span) -> Vec<TextPart> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut index = 0usize;
        let bytes = raw.as_bytes();
        while index < bytes.len() {
            let ch = raw[index..].chars().next().unwrap();
            if ch == '\\' {
                index += 1;
                if index >= bytes.len() {
                    break;
                }
                let escaped = raw[index..].chars().next().unwrap();
                index += escaped.len_utf8();
                match escaped {
                    'n' => literal.push('\n'),
                    't' => literal.push('\t'),
                    'r' => literal.push('\r'),
                    '0' => literal.push('\0'),
                    '\\' => literal.push('\\'),
                    '"' => literal.push('"'),
                    '{' => literal.push('{'),
                    '}' => literal.push('}'),
                    'u' => {
                        if raw[index..].starts_with('{') {
                            if let Some(close) = raw[index..].find('}') {
                                let digits = &raw[index + 1..index + close];
                                if let Ok(value) = u32::from_str_radix(digits, 16) {
                                    if let Some(decoded) = char::from_u32(value) {
                                        literal.push(decoded);
                                    }
                                }
                                index += close + 1;
                            }
                        }
                    }
                    other => literal.push(other),
                }
            } else if ch == '{' {
                if !literal.is_empty() {
                    parts.push(TextPart::Literal(std::mem::take(&mut literal)));
                }
                let content_start = index + 1;
                let mut depth = 1usize;
                let mut cursor = content_start;
                let mut in_text = false;
                let mut escaped = false;
                while cursor < bytes.len() {
                    let current = raw[cursor..].chars().next().unwrap();
                    if in_text {
                        if escaped {
                            escaped = false;
                        } else if current == '\\' {
                            escaped = true;
                        } else if current == '"' {
                            in_text = false;
                        }
                    } else if current == '\\' {
                        // An escaped quote or brace inside the interpolation is
                        // an escape in the outer text, not a string delimiter.
                        cursor += current.len_utf8();
                        if cursor < bytes.len() {
                            let next = raw[cursor..].chars().next().unwrap();
                            cursor += next.len_utf8();
                        }
                        continue;
                    } else if current == '"' {
                        in_text = true;
                    } else if current == '{' {
                        depth += 1;
                    } else if current == '}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    cursor += current.len_utf8();
                }
                if depth != 0 {
                    self.error("P0020", "unterminated interpolation in text literal", span);
                    break;
                }
                let inner = &raw[content_start..cursor];
                index = cursor + 1;
                if inner.is_empty() {
                    parts.push(TextPart::Literal(String::new()));
                    continue;
                }
                let decoded = decode_simple_text(inner);
                let (expr_source, spec) = split_format_spec(&decoded);
                // The inline expression is lexed on its own, so shift its
                // spans onto the source. Without the quote and interpolation
                // offsets, an interpolation at the start of a text literal
                // shares a start offset with the literal itself and can
                // overwrite its recorded type.
                let base = span.start + 1 + content_start;
                if let Some(expr) = self.parse_inline_expr(expr_source, base) {
                    parts.push(TextPart::Expr { expr, spec });
                }
            } else if ch == '}' {
                literal.push('}');
                index += 1;
            } else {
                literal.push(ch);
                index += ch.len_utf8();
            }
        }
        if !literal.is_empty() || parts.is_empty() {
            parts.push(TextPart::Literal(literal));
        }
        parts
    }

    fn parse_inline_expr(&mut self, source: &str, base: usize) -> Option<Expr> {
        let lexed = lex(source);
        let mut tokens = lexed.tokens;
        for token in &mut tokens {
            token.span = Span::new(token.span.start + base, token.span.end + base);
        }
        let mut sub = Parser {
            source,
            tokens,
            pos: 0,
            diagnostics: Vec::new(),
            nesting: 1,
        };
        let expr = sub.parse_expr();
        sub.skip_newlines();
        if !sub.at_eof() {
            sub.error(
                "P0021",
                "the interpolation contains extra tokens",
                sub.span(),
            );
        }
        for diagnostic in &mut sub.diagnostics {
            diagnostic.span = Span::new(diagnostic.span.start + base, diagnostic.span.end + base);
        }
        self.diagnostics.extend(sub.diagnostics);
        if matches!(expr.kind, ExprKind::Tuple(ref items) if items.is_empty()) {
            return None;
        }
        Some(expr)
    }
}

fn split_format_spec(inner: &str) -> (&str, Option<String>) {
    let mut depth = 0usize;
    let mut in_text = false;
    let mut escaped = false;
    for (index, ch) in inner.char_indices() {
        if in_text {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_text = false;
            }
            continue;
        }
        match ch {
            '"' => in_text = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                let spec = inner[index + 1..].trim();
                let expr = inner[..index].trim();
                return (expr, Some(spec.to_string()));
            }
            _ => {}
        }
    }
    (inner.trim(), None)
}

fn decode_simple_text(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('{') => out.push('{'),
                Some('}') => out.push('}'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> ParseResult {
        parse_program(source)
    }

    #[test]
    fn parses_hello_world() {
        let result = parse("fn main() {\n    print(\"Hello, world!\")\n}\n");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(result.program.items.len(), 1);
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("expected a function");
        };
        assert_eq!(function.name, "main");
        let FnBody::Block(block) = &function.body else {
            panic!("expected a block");
        };
        assert_eq!(block.statements.len(), 0);
        assert!(block.tail.is_some(), "the final call is the block value");
    }

    #[test]
    fn parses_let_var_and_if() {
        let source = "fn main() {\n    var count = 0\n    let label = if count == 0 { \"zero\" } else { \"many\" }\n    count += 1\n}\n";
        let result = parse(source);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    }

    #[test]
    fn parses_struct_enum_and_match() {
        let source = r#"
type Point = { x: Int, y: Int }
enum Shape {
    Circle(radius: Float)
    Empty
}
fn area(shape: &Shape) -> Float {
    return match shape {
        .Circle(r) => 3.0 * r * r
        .Empty => 0.0
    }
}
"#;
        let result = parse(source);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(result.program.items.len(), 3);
    }

    #[test]
    fn parses_pure_functions() {
        let result = parse("fn identity(value: Int) -> Int pure { return value }\n");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("expected a function");
        };
        assert!(function.is_pure);
    }

    #[test]
    fn parses_for_range_and_closure() {
        let source = "fn main() {\n    var total = 0\n    for i in 0..<10 {\n        total += i\n    }\n    let add = |a: Int, b: Int| a + b\n}\n";
        let result = parse(source);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    }

    #[test]
    fn parses_interpolation() {
        let source =
            "fn main() {\n    let name = \"Ada\"\n    print(\"Hello, {name}! {1 + 2}\")\n}\n";
        let result = parse(source);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("expected a function");
        };
        let FnBody::Block(block) = &function.body else {
            panic!("expected a block");
        };
        let Some(tail) = &block.tail else {
            panic!("expected a tail expression");
        };
        let ExprKind::Call { args, .. } = &tail.kind else {
            panic!("expected a call");
        };
        let ExprKind::Text(parts) = &args[0].value.kind else {
            panic!("expected interpolated text");
        };
        assert!(parts.iter().any(|p| matches!(p, TextPart::Expr { .. })));
    }

    #[test]
    fn parses_concise_array_and_map_types() {
        let source = r#"
type Index = {Text: Int[]}
type Fixed = Int[3]
type Counter = { value: Int }
fn types(a: Int[], b: Int[3], c: Int[][4], d: Int?[], e: Int[]?, f: {Text: Int[]}) {}
"#;
        let result = parse(source);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

        let ItemKind::Struct(index) = &result.program.items[0].kind else {
            panic!("expected Index");
        };
        let StructKind::Alias(index_ty) = &index.kind else {
            panic!("Index must be a map alias");
        };
        let TypeKind::Map(key, value) = &index_ty.kind else {
            panic!("Index must use the map type");
        };
        assert!(matches!(&key.kind, TypeKind::Path { path, .. } if path == &["Text"]));
        assert!(matches!(
            &value.kind,
            TypeKind::Path { path, args }
                if path == &["List"]
                    && matches!(&args[0].kind, TypeKind::Path { path, .. } if path == &["Int"])
        ));

        let ItemKind::Struct(fixed) = &result.program.items[1].kind else {
            panic!("expected Fixed");
        };
        assert!(matches!(
            &fixed.kind,
            StructKind::Alias(ty) if matches!(ty.kind, TypeKind::Array(_, 3))
        ));

        let ItemKind::Struct(counter) = &result.program.items[2].kind else {
            panic!("expected Counter");
        };
        assert!(matches!(counter.kind, StructKind::Product));
    }

    #[test]
    fn reports_missing_brace() {
        let result = parse("fn main() {\n    print(1)\n");
        assert!(result.diagnostics.iter().any(|d| d.code == "P0001"));
    }

    #[test]
    fn rejects_two_statements_on_one_line() {
        let result = parse("fn main() { let a = 1 let b = 2 }");
        assert!(result.diagnostics.iter().any(|d| d.code == "P0003"));
    }
}
