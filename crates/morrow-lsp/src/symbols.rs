//! A file-local symbol table built from the parsed program.
//!
//! The checker already resolves names, but it does not keep declaration spans
//! for tooling. This module walks the same AST and records what the language
//! server needs: names, kinds, signatures, doc comments, inferred types and the
//! block a local belongs to.

use std::collections::HashMap;

use morrow_diagnostics::Span;
use morrow_semantics::Ty;
use morrow_syntax::{
    Block, Expr, ExprKind, FnBody, FnDecl, Item, ItemKind, Pattern, PatternKind, Program, Stmt,
    StmtKind, StructKind, StructRepr, TypeExpr, TypeKind, VariantFields, Visibility,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Type,
    Enum,
    Variant,
    Field,
    Constant,
    Variable,
    Parameter,
    Module,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub name_span: Span,
    pub detail: String,
    pub doc: Option<String>,
    pub ty: Option<Ty>,
    pub container: Option<String>,
    /// The block that can see a local, or the whole item for a declaration.
    pub scope: Span,
    pub visibility: Visibility,
}

impl Symbol {}

#[derive(Clone, Debug)]
pub struct Symbols {
    pub items: Vec<Symbol>,
    pub locals: Vec<Symbol>,
}

impl Symbols {
    pub fn collect(program: &Program, source: &str, types: &HashMap<usize, Ty>) -> Symbols {
        let mut collector = Collector {
            source,
            types,
            items: Vec::new(),
            locals: Vec::new(),
        };
        for item in &program.items {
            collector.item(item);
        }
        Symbols {
            items: collector.items,
            locals: collector.locals,
        }
    }

    /// Resolve a name at an offset. Locals win over items; a receiver type
    /// narrows a method name to one `extend` block.
    pub fn resolve(&self, name: &str, offset: usize, receiver: Option<&str>) -> Option<&Symbol> {
        let local = self
            .locals
            .iter()
            .filter(|symbol| {
                symbol.name == name && symbol.scope.start <= offset && offset <= symbol.scope.end
            })
            .filter(|symbol| symbol.name_span.start <= offset)
            .max_by_key(|symbol| symbol.name_span.start);
        if local.is_some() {
            return local;
        }
        if let Some(receiver) = receiver {
            if let Some(method) = self
                .items
                .iter()
                .filter(|symbol| symbol.name == name && symbol.kind == SymbolKind::Method)
                .find(|symbol| symbol.container.as_deref() == Some(receiver))
            {
                return Some(method);
            }
        }
        let order = |kind: SymbolKind| match kind {
            SymbolKind::Function => 0,
            SymbolKind::Type | SymbolKind::Enum => 1,
            SymbolKind::Constant => 2,
            SymbolKind::Method => 3,
            SymbolKind::Variant => 4,
            _ => 5,
        };
        self.items
            .iter()
            .filter(|symbol| symbol.name == name)
            .min_by_key(|symbol| order(symbol.kind))
    }

    pub fn methods_for_type(&self, type_name: &str) -> Vec<&Symbol> {
        self.items
            .iter()
            .filter(|symbol| {
                symbol.kind == SymbolKind::Method && symbol.container.as_deref() == Some(type_name)
            })
            .collect()
    }

    /// Locals visible at an offset, newest declaration per name.
    pub fn visible_locals(&self, offset: usize) -> Vec<&Symbol> {
        let mut visible: Vec<&Symbol> = self
            .locals
            .iter()
            .filter(|symbol| {
                symbol.scope.start <= offset
                    && offset <= symbol.scope.end
                    && symbol.name_span.start <= offset
            })
            .collect();
        visible.sort_by_key(|symbol| symbol.name_span.start);
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for symbol in visible.into_iter().rev() {
            if seen.insert(symbol.name.clone()) {
                out.push(symbol);
            }
        }
        out
    }

    pub fn top_level(&self) -> impl Iterator<Item = &Symbol> {
        self.items.iter().filter(|symbol| {
            matches!(
                symbol.kind,
                SymbolKind::Function
                    | SymbolKind::Type
                    | SymbolKind::Enum
                    | SymbolKind::Constant
                    | SymbolKind::Module
            )
        })
    }
}

struct Collector<'a> {
    source: &'a str,
    types: &'a HashMap<usize, Ty>,
    items: Vec<Symbol>,
    locals: Vec<Symbol>,
}

impl<'a> Collector<'a> {
    fn item(&mut self, item: &Item) {
        match &item.kind {
            ItemKind::Function(function) => self.function(function, None, item.visibility),
            ItemKind::GlobalVar(variable) => {
                let name = &variable.name;
                self.items.push(Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    name_span: variable.name_span,
                    detail: format!(
                        "var {}{}",
                        name,
                        variable
                            .ty
                            .as_ref()
                            .map(|ty| format!(": {}", type_text(ty)))
                            .unwrap_or_default()
                    ),
                    doc: doc_comment(self.source, item.span.start),
                    ty: variable.ty.as_ref().and_then(type_ty),
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
            }
            ItemKind::Constant(constant) => {
                let name = &constant.name;
                self.items.push(Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Constant,
                    name_span: constant.name_span,
                    detail: format!(
                        "const {}{}",
                        name,
                        constant
                            .ty
                            .as_ref()
                            .map(|ty| format!(": {}", type_text(ty)))
                            .unwrap_or_default()
                    ),
                    doc: doc_comment(self.source, item.span.start),
                    ty: constant.ty.as_ref().and_then(type_ty),
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
            }
            ItemKind::Struct(decl) => {
                let detail = match &decl.kind {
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
                            if decl.fields.is_empty() {
                                format!("class {}({params})", decl.name)
                            } else {
                                format!("class {}({params}) {{ {fields} }}", decl.name)
                            }
                        } else {
                            let prefix = match &decl.repr {
                                StructRepr::Struct => "@struct ".to_string(),
                                StructRepr::CStruct(c_name) => {
                                    format!("@cstruct(\"{c_name}\") ")
                                }
                                StructRepr::None => String::new(),
                            };
                            if decl.fields.is_empty() {
                                format!("{prefix}type {}", decl.name)
                            } else {
                                format!("{prefix}type {} = {{ {fields} }}", decl.name)
                            }
                        }
                    }
                    StructKind::Distinct(inner) => {
                        format!("type {} = distinct {}", decl.name, type_text(inner))
                    }
                    StructKind::Alias(inner) => {
                        format!("alias {} = {}", decl.name, type_text(inner))
                    }
                };
                self.items.push(Symbol {
                    name: decl.name.clone(),
                    kind: SymbolKind::Type,
                    name_span: decl.name_span,
                    detail,
                    doc: doc_comment(self.source, item.span.start),
                    ty: None,
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
                for field in &decl.fields {
                    self.items.push(Symbol {
                        name: field.name.clone(),
                        kind: SymbolKind::Field,
                        name_span: field.name_span,
                        detail: format!("{}: {}", field.name, type_text(&field.ty)),
                        doc: None,
                        ty: type_ty(&field.ty),
                        container: Some(decl.name.clone()),
                        scope: item.span,
                        visibility: if field.public {
                            Visibility::Public
                        } else {
                            Visibility::Private
                        },
                    });
                }
            }
            ItemKind::Enum(decl) => {
                self.items.push(Symbol {
                    name: decl.name.clone(),
                    kind: SymbolKind::Enum,
                    name_span: decl.name_span,
                    detail: format!("enum {}", decl.name),
                    doc: doc_comment(self.source, item.span.start),
                    ty: None,
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
                for variant in &decl.variants {
                    let payload = match &variant.fields {
                        VariantFields::Unit => String::new(),
                        VariantFields::Tuple(types) => format!(
                            "({})",
                            types.iter().map(type_text).collect::<Vec<_>>().join(", ")
                        ),
                        VariantFields::Named(fields) => format!(
                            " {{ {} }}",
                            fields
                                .iter()
                                .map(|field| format!("{}: {}", field.name, type_text(&field.ty)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    };
                    self.items.push(Symbol {
                        name: variant.name.clone(),
                        kind: SymbolKind::Variant,
                        name_span: variant.name_span,
                        detail: format!("{}.{}{}", decl.name, variant.name, payload),
                        doc: None,
                        ty: None,
                        container: Some(decl.name.clone()),
                        scope: item.span,
                        visibility: item.visibility,
                    });
                }
            }
            ItemKind::Extend(decl) => {
                let target = base_type_name(&decl.target);
                for method in &decl.methods {
                    self.function(method, target.clone(), item.visibility);
                }
            }
            ItemKind::Trait(decl) => {
                self.items.push(Symbol {
                    name: decl.name.clone(),
                    kind: SymbolKind::Type,
                    name_span: decl.name_span,
                    detail: format!("trait {}", decl.name),
                    doc: doc_comment(self.source, item.span.start),
                    ty: None,
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
                for method in &decl.methods {
                    self.function(method, Some(decl.name.clone()), item.visibility);
                }
            }
            ItemKind::Use(decl) => {
                let name = decl
                    .alias
                    .clone()
                    .or_else(|| decl.path.last().cloned())
                    .unwrap_or_default();
                self.items.push(Symbol {
                    name,
                    kind: SymbolKind::Module,
                    name_span: decl.span,
                    detail: format!("use {}", decl.path.join(".")),
                    doc: None,
                    ty: None,
                    container: None,
                    scope: item.span,
                    visibility: item.visibility,
                });
            }
            ItemKind::Unsupported { keyword } => {
                let _ = keyword;
            }
        }
    }

    fn function(&mut self, function: &FnDecl, container: Option<String>, visibility: Visibility) {
        let kind = if container.is_some() || function.has_self() {
            SymbolKind::Method
        } else {
            SymbolKind::Function
        };
        self.items.push(Symbol {
            name: function.name.clone(),
            kind,
            name_span: function.name_span,
            detail: signature(function, visibility),
            doc: doc_comment(self.source, function.span.start),
            ty: function.ret.as_ref().and_then(type_ty),
            container: container.clone(),
            scope: function.span,
            visibility,
        });
        for param in &function.params {
            if param.name == "self" {
                continue;
            }
            self.locals.push(Symbol {
                name: param.name.clone(),
                kind: SymbolKind::Parameter,
                name_span: param.name_span,
                detail: format!("{}: {}", param.name, type_text(&param.ty)),
                doc: None,
                ty: type_ty(&param.ty),
                container: container.clone(),
                scope: function.span,
                visibility,
            });
        }
        match &function.body {
            FnBody::Block(block) => self.block(block),
            FnBody::Expr(expr) => self.expr(expr, function.span),
        }
        for condition in function.requires.iter().chain(&function.ensures) {
            self.expr(condition, function.span);
        }
    }

    fn block(&mut self, block: &Block) {
        for statement in &block.statements {
            self.stmt(statement, block.span);
        }
        if let Some(tail) = &block.tail {
            self.expr(tail, block.span);
        }
    }

    fn stmt(&mut self, statement: &Stmt, scope: Span) {
        match &statement.kind {
            StmtKind::Let {
                pattern, ty, value, ..
            } => {
                let inferred = ty.as_ref().and_then(type_ty).or_else(|| {
                    self.types
                        .get(&value.span.start)
                        .cloned()
                        .or_else(|| inferred_expression_type(self, value))
                        .filter(|_| simple_binding(pattern))
                });
                self.pattern(pattern, scope, inferred);
                self.expr(value, scope);
            }
            StmtKind::Var {
                name,
                name_span,
                ty,
                value,
            } => {
                let inferred = ty.as_ref().and_then(type_ty).or_else(|| {
                    value.as_ref().and_then(|value| {
                        self.types
                            .get(&value.span.start)
                            .cloned()
                            .or_else(|| inferred_expression_type(self, value))
                    })
                });
                self.locals.push(Symbol {
                    name: name.clone(),
                    kind: SymbolKind::Variable,
                    name_span: *name_span,
                    detail: match (&inferred, ty) {
                        (Some(found), _) => format!("{name}: {found}"),
                        (None, Some(ty)) => format!("{name}: {}", type_text(ty)),
                        _ => name.clone(),
                    },
                    doc: None,
                    ty: inferred,
                    container: None,
                    scope,
                    visibility: Visibility::Private,
                });
                if let Some(value) = value {
                    self.expr(value, scope);
                }
            }
            StmtKind::Assign { place, value, .. } => {
                self.expr(place, scope);
                self.expr(value, scope);
            }
            StmtKind::Expr(expr) => self.expr(expr, scope),
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value, scope);
                }
            }
            StmtKind::Throw(value) => self.expr(value, scope),
            StmtKind::Break { value, .. } => {
                if let Some(value) = value {
                    self.expr(value, scope);
                }
            }
            StmtKind::Continue { .. } => {}
            StmtKind::Defer(block) => self.block(block),
            StmtKind::Region { block, .. } | StmtKind::Scope { block } => self.block(block),
            StmtKind::Item(item) => self.item(item),
        }
    }

    fn pattern(&mut self, pattern: &Pattern, scope: Span, ty: Option<Ty>) {
        match &pattern.kind {
            PatternKind::Binding { name, sub } => {
                if name != "_" {
                    self.locals.push(Symbol {
                        name: name.clone(),
                        kind: SymbolKind::Variable,
                        name_span: pattern.span,
                        detail: match &ty {
                            Some(found) => format!("{name}: {found}"),
                            None => name.clone(),
                        },
                        doc: None,
                        ty: ty.clone(),
                        container: None,
                        scope,
                        visibility: Visibility::Private,
                    });
                }
                if let Some(sub) = sub {
                    self.pattern(sub, scope, None);
                }
            }
            PatternKind::Tuple(items) => {
                let element_types = match &ty {
                    Some(Ty::Tuple(items)) => items.clone(),
                    _ => Vec::new(),
                };
                for (index, item) in items.iter().enumerate() {
                    self.pattern(item, scope, element_types.get(index).cloned());
                }
            }
            PatternKind::Enum { fields, named, .. } => {
                for field in fields {
                    self.pattern(field, scope, None);
                }
                for (_, field) in named {
                    self.pattern(field, scope, None);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for (_, field) in fields {
                    self.pattern(field, scope, None);
                }
            }
            PatternKind::Wildcard | PatternKind::Literal(_) | PatternKind::Range { .. } => {}
        }
    }

    fn expr(&mut self, expr: &Expr, scope: Span) {
        match &expr.kind {
            ExprKind::Path(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Text(_)
            | ExprKind::Char(_)
            | ExprKind::Bytes(_)
            | ExprKind::Variant { .. } => {}
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.expr(item, scope);
                }
            }
            ExprKind::Object(fields) | ExprKind::StructLit { fields, .. } => {
                for (_, value) in fields {
                    self.expr(value, scope);
                }
            }
            ExprKind::MapLit(entries) => {
                for (key, value) in entries {
                    self.expr(key, scope);
                    self.expr(value, scope);
                }
            }
            ExprKind::Field { base, .. } | ExprKind::OptionalField { base, .. } => {
                self.expr(base, scope)
            }
            ExprKind::Index { base, index } => {
                self.expr(base, scope);
                self.expr(index, scope);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee, scope);
                for arg in args {
                    self.expr(&arg.value, scope);
                }
            }
            ExprKind::GenericCall { args, .. } => {
                for arg in args {
                    self.expr(&arg.value, scope);
                }
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                self.expr(receiver, scope);
                for arg in args {
                    self.expr(&arg.value, scope);
                }
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Try(expr)
            | ExprKind::Cast { expr, .. }
            | ExprKind::Spread(expr) => {
                self.expr(expr, scope);
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::Range {
                start: left,
                end: right,
                ..
            } => {
                self.expr(left, scope);
                self.expr(right, scope);
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond, scope);
                self.block(then_block);
                if let Some(branch) = else_branch {
                    self.expr(branch, scope);
                }
            }
            ExprKind::IfLet {
                pattern,
                value,
                then_block,
                else_branch,
            } => {
                self.expr(value, scope);
                let inner = then_block.span;
                self.pattern(pattern, inner, None);
                self.block(then_block);
                if let Some(branch) = else_branch {
                    self.expr(branch, scope);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, scope);
                for arm in arms {
                    self.pattern(&arm.pattern, arm.span, None);
                    if let Some(guard) = &arm.guard {
                        self.expr(guard, arm.span);
                    }
                    self.expr(&arm.body, arm.span);
                }
            }
            ExprKind::Loop { block, .. } => self.block(block),
            ExprKind::While { cond, body, .. } => {
                self.expr(cond, scope);
                self.block(body);
            }
            ExprKind::For {
                pattern,
                iter,
                body,
                ..
            } => {
                self.expr(iter, scope);
                let element = self.types.get(&iter.span.start).and_then(|ty| match ty {
                    Ty::List(inner)
                    | Ty::Array(inner, _)
                    | Ty::Slice(inner)
                    | Ty::Set(inner)
                    | Ty::Queue(inner)
                    | Ty::Stack(inner)
                    | Ty::Deque(inner) => Some((**inner).clone()),
                    Ty::Map(key, value) => {
                        Some(Ty::Tuple(vec![(**key).clone(), (**value).clone()]))
                    }
                    Ty::Range => Some(Ty::Int),
                    _ => None,
                });
                self.pattern(pattern, body.span, element);
                self.block(body);
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::Closure { params, body, .. } => {
                for param in params {
                    self.locals.push(Symbol {
                        name: param.name.clone(),
                        kind: SymbolKind::Parameter,
                        name_span: param.name_span,
                        detail: format!("{}: {}", param.name, type_text(&param.ty)),
                        doc: None,
                        ty: type_ty(&param.ty),
                        container: None,
                        scope: body.span,
                        visibility: Visibility::Private,
                    });
                }
                self.expr(body, body.span);
            }
            ExprKind::Catch {
                expr,
                binding,
                block,
            } => {
                self.expr(expr, scope);
                if !binding.is_empty() {
                    if let Some(span) = find_word(self.source, expr.span.join(block.span), binding)
                    {
                        self.locals.push(Symbol {
                            name: binding.clone(),
                            kind: SymbolKind::Variable,
                            name_span: span,
                            detail: binding.clone(),
                            doc: None,
                            ty: None,
                            container: None,
                            scope: block.span,
                            visibility: Visibility::Private,
                        });
                    }
                }
                self.block(block);
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value, scope);
                }
            }
            ExprKind::Throw(value) => self.expr(value, scope),
            ExprKind::Break { value, .. } => {
                if let Some(value) = value {
                    self.expr(value, scope);
                }
            }
            ExprKind::Continue { .. } => {}
            ExprKind::Unsafe(block) => self.block(block),
        }
    }
}

fn simple_binding(pattern: &Pattern) -> bool {
    matches!(pattern.kind, PatternKind::Binding { .. })
}

/// Type a literal or a known local without the checker. The language server
/// answers completion on code that does not parse yet, where the checker did
/// not run.
fn inferred_expression_type(collector: &Collector<'_>, expr: &Expr) -> Option<Ty> {
    match &expr.kind {
        ExprKind::Text(_) => Some(Ty::Text),
        ExprKind::Int(_) => Some(Ty::Int),
        ExprKind::Float(_) => Some(Ty::Float),
        ExprKind::Bool(_) => Some(Ty::Bool),
        ExprKind::Char(_) => Some(Ty::Char),
        ExprKind::Bytes(_) => Some(Ty::Bytes),
        ExprKind::Array(items) => items
            .first()
            .and_then(|item| inferred_expression_type(collector, item))
            .map(Ty::list),
        ExprKind::Path(path) if path.len() == 1 => collector
            .locals
            .iter()
            .rev()
            .find(|symbol| symbol.name == path[0] && symbol.name_span.start < expr.span.start)
            .and_then(|symbol| symbol.ty.clone()),
        ExprKind::StructLit { path, .. } => path.last().cloned().map(Ty::Named),
        ExprKind::Call { callee, args } => {
            let ExprKind::Path(path) = &callee.kind else {
                return None;
            };
            match path
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["TextBuilder", "new"] => Some(Ty::TextBuilder),
                ["Regex", "new"] => Some(Ty::Regex),
                ["ArgParser", "new"] => Some(Ty::ArgParser),
                ["Float", "parse"] => Some(Ty::Float),
                ["Bool", "parse"] => Some(Ty::Bool),
                ["Iterator", "of"] => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(|inner| Ty::Iterator(Box::new(inner))),
                ["Queue", "of"] => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::queue),
                ["Stack", "of"] => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::stack),
                ["Deque", "of"] => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::deque),
                _ => None,
            }
        }
        ExprKind::MethodCall {
            receiver,
            name,
            args,
            ..
        } => {
            let ExprKind::Path(path) = &receiver.kind else {
                return None;
            };
            match (path.last().map(String::as_str), name.as_str()) {
                (Some("TextBuilder"), "new") => Some(Ty::TextBuilder),
                (Some("Queue"), "of") => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::queue),
                (Some("Stack"), "of") => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::stack),
                (Some("Deque"), "of") => args
                    .first()
                    .and_then(|arg| inferred_expression_type(collector, &arg.value))
                    .map(Ty::deque),
                _ => None,
            }
        }
        _ => None,
    }
}

fn find_word(source: &str, span: Span, word: &str) -> Option<Span> {
    let text = source.get(span.start..span.end)?;
    let mut offset = 0;
    while let Some(index) = text[offset..].find(word) {
        let start = offset + index;
        let end = start + word.len();
        let before_ok = start == 0
            || !text[..start]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
        let after_ok = end == text.len()
            || !text[end..]
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
        if before_ok && after_ok {
            return Some(Span::new(span.start + start, span.start + end));
        }
        offset = end;
    }
    None
}

pub fn signature(function: &FnDecl, visibility: Visibility) -> String {
    let mut out = String::new();
    if visibility != Visibility::Private {
        out.push_str("pub ");
    }
    if function.is_unsafe {
        out.push_str("unsafe ");
    }
    if function.is_comptime {
        out.push_str("comptime ");
    }
    out.push_str("fn ");
    out.push_str(&function.name);
    if !function.generics.is_empty() {
        out.push('<');
        out.push_str(&function.generics.join(", "));
        out.push('>');
    }
    out.push('(');
    let params = function
        .params
        .iter()
        .map(|param| format!("{}: {}", param.name, type_text(&param.ty)))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&params);
    out.push(')');
    if let Some(ret) = &function.ret {
        out.push_str(" -> ");
        out.push_str(&type_text(ret));
    }
    if !function.throws.is_empty() {
        out.push_str(" throws ");
        out.push_str(
            &function
                .throws
                .iter()
                .map(type_text)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    out
}

pub fn type_text(ty: &TypeExpr) -> String {
    match &ty.kind {
        TypeKind::Path { path, args } => {
            let mut out = path.join(".");
            if !args.is_empty() {
                out.push('<');
                out.push_str(&args.iter().map(type_text).collect::<Vec<_>>().join(", "));
                out.push('>');
            }
            out
        }
        TypeKind::Read(inner) => format!("view {}", type_text(inner)),
        TypeKind::Write(inner) => format!("mut {}", type_text(inner)),
        TypeKind::Function {
            params,
            ret,
            throws,
        } => {
            let mut out = format!(
                "fn({}) -> {}",
                params.iter().map(type_text).collect::<Vec<_>>().join(", "),
                type_text(ret)
            );
            if !throws.is_empty() {
                out.push_str(" throws ");
                out.push_str(&throws.iter().map(type_text).collect::<Vec<_>>().join(", "));
            }
            out
        }
        TypeKind::Tuple(items) => format!(
            "({})",
            items.iter().map(type_text).collect::<Vec<_>>().join(", ")
        ),
        TypeKind::Array(inner, length) => format!("[{}; {}]", type_text(inner), length),
        TypeKind::Slice(inner) => format!("view [{}]", type_text(inner)),
        TypeKind::Map(key, value) => format!("{{{}: {}}}", type_text(key), type_text(value)),
        TypeKind::Dyn(names) => format!("dyn {}", names.join(" + ")),
        TypeKind::Option(inner) => format!("{}?", type_text(inner)),
    }
}

pub fn type_ty(ty: &TypeExpr) -> Option<Ty> {
    match &ty.kind {
        TypeKind::Option(inner) => Some(Ty::option(type_ty(inner)?)),
        TypeKind::Read(inner) | TypeKind::Write(inner) => type_ty(inner),
        TypeKind::Map(key, value) => {
            Some(Ty::Map(Box::new(type_ty(key)?), Box::new(type_ty(value)?)))
        }
        TypeKind::Array(inner, length) => Some(Ty::Array(Box::new(type_ty(inner)?), *length)),
        TypeKind::Tuple(items) => Some(Ty::Tuple(
            items.iter().map(type_ty).collect::<Option<Vec<_>>>()?,
        )),
        TypeKind::Path { path, args } => {
            let name = path.last()?.as_str();
            match name {
                "Unit" => Some(Ty::Unit),
                "Never" => Some(Ty::Never),
                "Int" => Some(Ty::Int),
                "Float" => Some(Ty::Float),
                "Bool" => Some(Ty::Bool),
                "Char" => Some(Ty::Char),
                "Text" => Some(Ty::Text),
                "Bytes" => Some(Ty::Bytes),
                "Json" => Some(Ty::Json),
                "Range" => Some(Ty::Range),
                "List" if args.len() == 1 => Some(Ty::list(type_ty(&args[0])?)),
                "Map" if args.len() == 2 => Some(Ty::Map(
                    Box::new(type_ty(&args[0])?),
                    Box::new(type_ty(&args[1])?),
                )),
                "Set" if args.len() == 1 => Some(Ty::set(type_ty(&args[0])?)),
                "Queue" if args.len() == 1 => Some(Ty::queue(type_ty(&args[0])?)),
                "Stack" if args.len() == 1 => Some(Ty::stack(type_ty(&args[0])?)),
                "Deque" if args.len() == 1 => Some(Ty::deque(type_ty(&args[0])?)),
                "TextBuilder" if args.is_empty() => Some(Ty::TextBuilder),
                "Option" if args.len() == 1 => Some(Ty::option(type_ty(&args[0])?)),
                other => Some(Ty::Named(other.to_string())),
            }
        }
        TypeKind::Function { .. } | TypeKind::Slice(_) | TypeKind::Dyn(_) => None,
    }
}

pub fn base_type_name(ty: &TypeExpr) -> Option<String> {
    match &ty.kind {
        TypeKind::Path { path, .. } => path.last().cloned(),
        TypeKind::Read(inner) | TypeKind::Write(inner) | TypeKind::Option(inner) => {
            base_type_name(inner)
        }
        _ => None,
    }
}

/// Read the `///`, `//!` or `/** ... */` comment directly before a declaration.
pub fn doc_comment(source: &str, start: usize) -> Option<String> {
    let before = source.get(..start)?;
    let body = match before.rfind('\n') {
        Some(index) => &before[..index],
        None => return None,
    };
    let trimmed = body.trim_end();
    if trimmed.ends_with("*/") {
        let open = trimmed.rfind("/*")?;
        let text = &trimmed[open..];
        if !text.starts_with("/**") || text.starts_with("/**/") {
            return None;
        }
        let inner = text.trim_start_matches("/**").trim_end_matches("*/");
        let lines = inner
            .lines()
            .map(|line| line.trim().trim_start_matches('*').trim_start())
            .collect::<Vec<_>>()
            .join("\n");
        let cleaned = lines.trim().to_string();
        return (!cleaned.is_empty()).then_some(cleaned);
    }
    let mut lines = Vec::new();
    for line in body.lines().rev() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("///") {
            lines.push(text.trim_start().to_string());
        } else if let Some(text) = line.strip_prefix("//!") {
            lines.push(text.trim_start().to_string());
        } else {
            break;
        }
    }
    lines.reverse();
    let cleaned = lines.join("\n").trim().to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbols(source: &str) -> Symbols {
        let parsed = morrow_syntax::parse_program(source);
        let checked = morrow_semantics::check(&parsed.program);
        Symbols::collect(&parsed.program, source, &checked.types)
    }

    #[test]
    fn collects_items_docs_and_locals() {
        let source = "/// Adds two numbers.\nfn add(a: Int, b: Int) -> Int = a + b\n\nfn main() {\n    let total = add(1, 2)\n    print(total)\n}\n";
        let table = symbols(source);
        let add = table
            .items
            .iter()
            .find(|symbol| symbol.name == "add")
            .unwrap();
        assert_eq!(add.kind, SymbolKind::Function);
        assert_eq!(add.detail, "fn add(a: Int, b: Int) -> Int");
        assert_eq!(add.doc.as_deref(), Some("Adds two numbers."));
        let total = table.visible_locals(source.find("print").unwrap());
        assert!(total.iter().any(|symbol| symbol.name == "total"));
    }

    #[test]
    fn resolves_methods_by_receiver_type() {
        let source = "type Rect = { width: Float, height: Float }\nextend Rect {\n    fn area(self: view Rect) -> Float = self.width * self.height\n}\nfn main() { let r: Rect = { width: 1.0, height: 2.0 }; print(r.area()) }\n";
        let table = symbols(source);
        let area = table
            .items
            .iter()
            .find(|symbol| symbol.name == "area")
            .unwrap();
        assert_eq!(area.kind, SymbolKind::Method);
        assert_eq!(area.container.as_deref(), Some("Rect"));
        let at = source.find("area()").unwrap();
        assert_eq!(
            table
                .resolve("area", at, Some("Rect"))
                .map(|symbol| symbol.kind),
            Some(SymbolKind::Method)
        );
    }

    #[test]
    fn reads_block_doc_comments() {
        let source = "/**\n * A point.\n */\ntype Point = { x: Float, y: Float }\n";
        let table = symbols(source);
        let point = table
            .items
            .iter()
            .find(|symbol| symbol.name == "Point")
            .unwrap();
        assert_eq!(point.doc.as_deref(), Some("A point."));
    }
}
