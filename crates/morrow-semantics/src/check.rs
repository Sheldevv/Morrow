//! Semantic checking: symbols, types, moves, error sets and capabilities.

use std::collections::{BTreeSet, HashMap, HashSet};

use morrow_diagnostics::{Diagnostic, Span};
use morrow_syntax::*;

use crate::ty::{capability, Ty};

#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub name: String,
    pub ty: Ty,
    pub has_default: bool,
    pub public: bool,
}

#[derive(Clone, Debug)]
pub struct VariantInfo {
    pub name: String,
    pub fields: Vec<FieldInfo>,
}

#[derive(Clone, Debug, Default)]
pub struct StructInfo {
    pub fields: Vec<FieldInfo>,
    pub distinct: bool,
    pub alias: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EnumInfo {
    pub variants: Vec<VariantInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Value,
    Read,
    Write,
}

#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub name: String,
    pub ty: Ty,
    pub mode: Mode,
    pub has_default: bool,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub name: String,
    pub params: Vec<ParamInfo>,
    pub ret: Ty,
    pub errors: BTreeSet<String>,
    pub pure: bool,
    pub unsafe_fn: bool,
}

impl FnSig {
    /// A call to a `throws` function has its ordinary return type. Failure is a
    /// propagated signal, not a `Result` value; `Result` stays an explicit type
    /// that a function can choose to return.
    pub fn call_type(&self) -> Ty {
        self.ret.clone()
    }
}

#[derive(Clone, Debug)]
struct VarInfo {
    ty: Ty,
    mutable: bool,
    moved: bool,
}

pub struct CheckResult {
    pub diagnostics: Vec<Diagnostic>,
    /// Expression type by the byte offset of its first token. The interpreter
    /// uses this for leading-dot variants, which need the expected enum type.
    pub types: HashMap<usize, Ty>,
    /// Implicit conversions keyed by the expression's full span, so a conversion
    /// on a binary expression cannot affect its left operand (they share a start).
    pub conversions: HashMap<(usize, usize), Ty>,
}

pub fn check(program: &Program) -> CheckResult {
    check_with_options(program, true)
}

/// Check a library module. It has no `main`, but every declaration and body is
/// checked exactly like an executable. Used for `.mpk` library packages.
pub fn check_library(program: &Program) -> CheckResult {
    check_with_options(program, false)
}

fn check_with_options(program: &Program, require_main: bool) -> CheckResult {
    let mut checker = Checker::new(program);
    checker.run_with_options(require_main);
    CheckResult {
        diagnostics: checker.diagnostics,
        types: checker.expr_types,
        conversions: checker.conversions,
    }
}

struct Checker<'a> {
    program: &'a Program,
    structs: HashMap<String, StructInfo>,
    enums: HashMap<String, EnumInfo>,
    aliases: HashMap<String, Ty>,
    fns: HashMap<String, FnSig>,
    methods: HashMap<(String, String), FnSig>,
    consts: HashMap<String, Ty>,
    fn_decls: HashMap<String, &'a FnDecl>,
    method_decls: HashMap<(String, String), &'a FnDecl>,

    diagnostics: Vec<Diagnostic>,
    expr_types: HashMap<usize, Ty>,
    conversions: HashMap<(usize, usize), Ty>,
    scopes: Vec<HashMap<String, VarInfo>>,
    generic_names: HashSet<String>,
    return_ty: Ty,
    errors: BTreeSet<String>,
    pure: bool,
    loop_depth: usize,
    labels: Vec<String>,
    /// Greater than zero while the inner expression of a `catch` is checked:
    /// its failures are handled by that catch.
    caught: usize,
    /// Roots of collections under an active `for mut`: writing the collection
    /// itself would invalidate the iteration.
    iter_roots: Vec<String>,
    /// Effective leniency for the scope being checked.
    leniency: LeniencyConfig,
}

impl<'a> Checker<'a> {
    fn new(program: &'a Program) -> Self {
        Checker {
            program,
            structs: HashMap::new(),
            enums: HashMap::new(),
            aliases: HashMap::new(),
            fns: HashMap::new(),
            methods: HashMap::new(),
            consts: HashMap::new(),
            fn_decls: HashMap::new(),
            method_decls: HashMap::new(),
            diagnostics: Vec::new(),
            expr_types: HashMap::new(),
            conversions: HashMap::new(),
            scopes: Vec::new(),
            generic_names: HashSet::new(),
            return_ty: Ty::Unit,
            errors: BTreeSet::new(),
            pure: false,
            loop_depth: 0,
            labels: Vec::new(),
            caught: 0,
            iter_roots: Vec::new(),
            leniency: LeniencyConfig::default(),
        }
    }

    fn run_with_options(&mut self, require_main: bool) {
        self.leniency = self.program.default_leniency.clone();
        let file_attributes = self.program.file_attributes.clone();
        let mut settings = self.leniency.clone();
        for attribute in &file_attributes {
            if attribute.qualifier.as_deref() != Some("file") {
                self.error(
                    "T096",
                    "a file attribute must use `@file:name(...)`",
                    attribute.span,
                );
                continue;
            }
            self.apply_leniency_attribute(&mut settings, attribute);
        }
        self.leniency = settings;
        self.register_builtin_enums();
        self.register_names();
        self.resolve_aliases();
        self.resolve_structs();
        self.resolve_enums();
        self.register_signatures();
        self.check_consts();
        self.check_struct_defaults();
        self.check_bodies();
        self.check_uses();
        if require_main {
            self.check_main();
        }
    }

    // ------------------------------------------------------------------
    // Diagnostics and scopes
    // ------------------------------------------------------------------

    fn error(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(code, message, span));
    }

    /// Apply one leniency attribute to a settings value, reporting invalid
    /// qualifiers, arguments or placements.
    fn apply_leniency_attribute(&mut self, settings: &mut LeniencyConfig, attribute: &Attribute) {
        if let Some(result) = settings.apply_attribute(&attribute.name, &attribute.args) {
            if let Err(message) = result {
                self.error("T095", message, attribute.span);
            }
        }
    }

    fn enter_attributes(&mut self, attributes: &[Attribute]) -> LeniencyConfig {
        let saved = self.leniency.clone();
        let mut next = saved.clone();
        for attribute in attributes {
            if attribute.qualifier.is_some() {
                self.error(
                    "T096",
                    format!(
                        "`@{}:` is only valid on a file attribute; use `@{}` here",
                        attribute.qualifier.as_deref().unwrap_or_default(),
                        attribute.name
                    ),
                    attribute.span,
                );
                continue;
            }
            if is_leniency_attribute(&attribute.name) {
                self.apply_leniency_attribute(&mut next, attribute);
            }
        }
        self.leniency = next;
        saved
    }

    fn leave_attributes(&mut self, saved: LeniencyConfig) {
        self.leniency = saved;
    }

    fn record_conversion(&mut self, span: Span, actual: &Ty, expected: &Ty) {
        if span.end > span.start {
            self.conversions
                .insert((span.start, span.end), expected.clone());
        }
        let _ = actual;
    }

    fn implicit_conversion_allowed(&self, actual: &Ty, expected: &Ty) -> bool {
        if self.leniency.implicit_casts_enabled() {
            if *actual == Ty::Int && *expected == Ty::Float {
                return true;
            }
            if self.leniency.extended_casts_enabled() {
                if *actual == Ty::Char && *expected == Ty::Text {
                    return true;
                }
                if matches!(expected, Ty::Option(inner) if **inner == *actual) {
                    return true;
                }
            }
        }
        if self.leniency.dynamic_values_enabled() {
            if *expected == Ty::Json && json_encodable(actual) {
                return true;
            }
            if *actual == Ty::Json && dynamic_target_supported(expected) {
                return true;
            }
        }
        false
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, ty: Ty, mutable: bool) {
        if name == "_" {
            return;
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_string(),
                VarInfo {
                    ty,
                    mutable,
                    moved: false,
                },
            );
        }
    }

    fn declare_global(&mut self, name: &str, ty: Ty) {
        if self.scopes.is_empty() {
            self.scopes.push(HashMap::new());
        }
        self.declare(name, ty, false);
    }

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn lookup_mut(&mut self, name: &str) -> Option<&mut VarInfo> {
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.get_mut(name))
    }

    // ------------------------------------------------------------------
    // Collection
    // ------------------------------------------------------------------

    fn register_builtin_enums(&mut self) {
        self.enums.insert(
            "IOError".into(),
            EnumInfo {
                variants: vec![
                    VariantInfo {
                        name: "NotFound".into(),
                        fields: vec![],
                    },
                    VariantInfo {
                        name: "Denied".into(),
                        fields: vec![],
                    },
                    VariantInfo {
                        name: "Other".into(),
                        fields: vec![FieldInfo {
                            name: "message".into(),
                            ty: Ty::Text,
                            has_default: false,
                            public: true,
                        }],
                    },
                ],
            },
        );
        self.enums.insert(
            "ParseError".into(),
            EnumInfo {
                variants: vec![VariantInfo {
                    name: "Invalid".into(),
                    fields: vec![FieldInfo {
                        name: "message".into(),
                        ty: Ty::Text,
                        has_default: false,
                        public: true,
                    }],
                }],
            },
        );
        self.enums.insert(
            "OutOfRange".into(),
            EnumInfo {
                variants: vec![VariantInfo {
                    name: "Index".into(),
                    fields: vec![FieldInfo {
                        name: "index".into(),
                        ty: Ty::Int,
                        has_default: false,
                        public: true,
                    }],
                }],
            },
        );
    }

    fn register_names(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            match &item.kind {
                ItemKind::Struct(decl) => {
                    if self.is_type_name(&decl.name) {
                        self.duplicate_type(&decl.name, decl.name_span);
                    }
                    self.structs
                        .insert(decl.name.clone(), StructInfo::default());
                }
                ItemKind::Enum(decl) => {
                    if self.is_type_name(&decl.name) {
                        self.duplicate_type(&decl.name, decl.name_span);
                    }
                    self.enums.insert(decl.name.clone(), EnumInfo::default());
                }
                ItemKind::Function(function) => {
                    if self.fns.contains_key(&function.name) {
                        self.error(
                            "T002",
                            format!("function `{}` is declared twice", function.name),
                            function.name_span,
                        );
                    }
                    self.fn_decls.insert(function.name.clone(), function);
                }
                ItemKind::Constant(constant) => {
                    if self.consts.contains_key(&constant.name) {
                        self.error(
                            "T002",
                            format!("constant `{}` is declared twice", constant.name),
                            constant.name_span,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn is_type_name(&self, name: &str) -> bool {
        self.structs.contains_key(name) || self.enums.contains_key(name)
    }

    fn duplicate_type(&mut self, name: &str, span: Span) {
        self.error("T002", format!("type `{name}` is declared twice"), span);
    }

    fn resolve_aliases(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if decl.generics.len() > 0 {
                self.error(
                    "T090",
                    format!(
                        "generic type `{}` is parsed but monomorphisation is not implemented yet",
                        decl.name
                    ),
                    decl.name_span,
                );
                continue;
            }
            if let StructKind::Alias(inner) = &decl.kind {
                let ty = self.resolve_type(inner);
                if let Some(info) = self.structs.get_mut(&decl.name) {
                    info.alias = true;
                }
                self.aliases.insert(decl.name.clone(), ty);
            }
        }
    }

    fn resolve_structs(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if let Some(info) = self.structs.get_mut(&decl.name) {
                if info.alias {
                    continue;
                }
            }
            if let StructKind::Distinct(inner) = &decl.kind {
                let ty = self.resolve_type(inner);
                if let Some(info) = self.structs.get_mut(&decl.name) {
                    info.distinct = true;
                    info.fields = vec![FieldInfo {
                        name: "value".into(),
                        ty,
                        has_default: false,
                        public: false,
                    }];
                }
                continue;
            }
            if !matches!(decl.kind, StructKind::Product) {
                continue;
            }
            let mut fields = Vec::new();
            let mut names = HashSet::new();
            for field in &decl.fields {
                if !names.insert(field.name.clone()) {
                    self.error(
                        "T003",
                        format!("field `{}` appears twice in `{}`", field.name, decl.name),
                        field.name_span,
                    );
                }
                fields.push(FieldInfo {
                    name: field.name.clone(),
                    ty: self.resolve_type(&field.ty),
                    has_default: field.default.is_some(),
                    public: field.public,
                });
            }
            if let Some(info) = self.structs.get_mut(&decl.name) {
                info.fields = fields;
            }
        }
    }

    fn resolve_enums(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Enum(decl) = &item.kind else {
                continue;
            };
            if decl.generics.len() > 0 {
                self.error(
                    "T090",
                    format!(
                        "generic enum `{}` is parsed but monomorphisation is not implemented yet",
                        decl.name
                    ),
                    decl.name_span,
                );
            }
            let mut variants = Vec::new();
            let mut names = HashSet::new();
            for variant in &decl.variants {
                if !names.insert(variant.name.clone()) {
                    self.error(
                        "T003",
                        format!(
                            "variant `{}` appears twice in `{}`",
                            variant.name, decl.name
                        ),
                        variant.name_span,
                    );
                }
                let fields = match &variant.fields {
                    VariantFields::Unit => Vec::new(),
                    VariantFields::Tuple(types) => types
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| FieldInfo {
                            name: index.to_string(),
                            ty: self.resolve_type(ty),
                            has_default: false,
                            public: true,
                        })
                        .collect(),
                    VariantFields::Named(fields) => fields
                        .iter()
                        .map(|field| FieldInfo {
                            name: field.name.clone(),
                            ty: self.resolve_type(&field.ty),
                            has_default: field.default.is_some(),
                            public: field.public,
                        })
                        .collect(),
                };
                variants.push(VariantInfo {
                    name: variant.name.clone(),
                    fields,
                });
            }
            if let Some(info) = self.enums.get_mut(&decl.name) {
                info.variants = variants;
            }
        }
    }

    fn register_signatures(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
                    let sig = self.signature(function, None);
                    self.fns.insert(function.name.clone(), sig);
                }
                ItemKind::Extend(decl) => {
                    let target = match &decl.target.kind {
                        TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
                        _ => {
                            self.error("T091", "`extend` requires a named type", decl.target.span);
                            continue;
                        }
                    };
                    for method in &decl.methods {
                        let receiver = self.resolve_type(&decl.target);
                        let sig = self.signature(method, Some(&receiver));
                        if let Some(first) = method.params.first() {
                            if first.name != "self" {
                                self.error(
                                    "T004",
                                    "a method must have a parameter named `self`",
                                    method.name_span,
                                );
                            }
                        } else {
                            self.error(
                                "T004",
                                "a method must have a `self` parameter",
                                method.name_span,
                            );
                        }
                        let key = (target.clone(), method.name.clone());
                        if self.methods.contains_key(&key) {
                            self.error(
                                "T002",
                                format!("method `{}` is defined twice for `{target}`", method.name),
                                method.name_span,
                            );
                        }
                        self.methods.insert(key.clone(), sig);
                        self.method_decls.insert(key, method);
                    }
                }
                _ => {}
            }
        }
    }

    fn signature(&mut self, function: &FnDecl, receiver: Option<&Ty>) -> FnSig {
        self.generic_names.clear();
        for name in &function.generics {
            self.generic_names.insert(name.clone());
        }
        let mut params = Vec::new();
        let mut names = HashSet::new();
        for param in &function.params {
            if !names.insert(param.name.clone()) {
                self.error(
                    "T005",
                    format!("parameter `{}` appears twice", param.name),
                    param.name_span,
                );
            }
            let mut ty = self.resolve_type(&param.ty);
            if let (Some(receiver), true) = (receiver, param.name == "self") {
                if ty == Ty::Unknown {
                    ty = receiver.clone();
                }
            }
            if param.variadic {
                self.error(
                    "T092",
                    "variadic parameters are parsed but not implemented yet",
                    param.name_span,
                );
            }
            let mode = match param.mode {
                ParamMode::Value => Mode::Value,
                ParamMode::Read => Mode::Read,
                ParamMode::Write => Mode::Write,
            };
            params.push(ParamInfo {
                name: param.name.clone(),
                ty,
                mode,
                has_default: param.default.is_some(),
            });
        }
        let ret = match &function.ret {
            Some(ty) => self.resolve_type(ty),
            None => Ty::Unit,
        };
        let mut errors = BTreeSet::new();
        for ty in &function.throws {
            let resolved = self.resolve_type(ty);
            match &resolved {
                Ty::Named(name) if self.enums.contains_key(name) || is_builtin_error(name) => {
                    errors.insert(name.clone());
                }
                _ => self.error(
                    "E020",
                    format!("`throws` requires an enum error type, found `{resolved}`"),
                    ty.span,
                ),
            }
        }
        if function.generics.len() > 0 {
            self.error(
                "T090",
                format!(
                    "generic function `{}` is parsed but monomorphisation is not implemented yet",
                    function.name
                ),
                function.name_span,
            );
        }
        FnSig {
            name: function.name.clone(),
            params,
            ret,
            errors,
            pure: function.is_pure,
            unsafe_fn: function.is_unsafe,
        }
    }

    fn check_consts(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Constant(constant) = &item.kind else {
                continue;
            };
            let saved = self.enter_attributes(&item.attributes);
            self.scopes.clear();
            self.push_scope();
            let expected = constant.ty.as_ref().map(|ty| self.resolve_type(ty));
            let value_ty = self.check_expr(&constant.value, expected.as_ref());
            if let Some(expected) = &expected {
                self.expect(&value_ty, expected, constant.value.span);
            }
            let ty = expected.unwrap_or(value_ty);
            self.consts.insert(constant.name.clone(), ty.clone());
            self.declare_global(&constant.name, ty);
            self.pop_scope();
            self.leave_attributes(saved);
        }
    }

    fn check_struct_defaults(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                if !matches!(item.kind, ItemKind::Function(_) | ItemKind::Extend(_)) {
                    let saved = self.enter_attributes(&item.attributes);
                    self.leave_attributes(saved);
                }
                continue;
            };
            let saved = self.enter_attributes(&item.attributes);
            let info = self.structs.get(&decl.name).cloned().unwrap_or_default();
            self.scopes.clear();
            self.push_scope();
            for (index, field) in decl.fields.iter().enumerate() {
                if let Some(default) = &field.default {
                    let expected = info.fields.get(index).map(|f| f.ty.clone());
                    let ty = self.check_expr(default, expected.as_ref());
                    if let Some(expected) = expected {
                        self.expect(&ty, &expected, default.span);
                    }
                }
            }
            self.pop_scope();
            self.leave_attributes(saved);
        }
    }

    fn check_uses(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Use(use_decl) = &item.kind else {
                continue;
            };
            match use_decl.path.first().map(String::as_str) {
                Some("std") => {}
                Some("crate") => self.error(
                    "M010",
                    "module imports are not implemented yet; compile a single file",
                    use_decl.span,
                ),
                Some(other) => self.error(
                    "T006",
                    format!("unknown module `{other}`; only `std` imports are accepted in 0.1"),
                    use_decl.span,
                ),
                None => self.error("T006", "empty import path", use_decl.span),
            }
        }
    }

    fn check_main(&mut self) {
        let program: &'a Program = self.program;
        let has_tests = program.items.iter().any(|item| {
            item.attributes.iter().any(|attribute| attribute.is("test"))
                && matches!(&item.kind, ItemKind::Function(_))
        });
        let Some(main) = program.items.iter().find_map(|item| {
            if let ItemKind::Function(function) = &item.kind {
                if function.name == "main" {
                    return Some(function);
                }
            }
            None
        }) else {
            if !has_tests {
                self.error("T001", "this program has no `fn main()`", program.span);
            }
            return;
        };
        let sig = self.fns.get("main").cloned();
        if let Some(sig) = sig {
            if sig.ret != Ty::Unit {
                self.error(
                    "T001",
                    format!("`main` must return `Unit`, found `{}`", sig.ret),
                    main.name_span,
                );
            }
            for param in &sig.params {
                if !param.ty.is_capability() {
                    self.error(
                        "T007",
                        format!(
                            "`main` parameters must be capabilities, found `{}`",
                            param.ty
                        ),
                        main.name_span,
                    );
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Types
    // ------------------------------------------------------------------

    fn resolve_type(&mut self, ty: &TypeExpr) -> Ty {
        match &ty.kind {
            TypeKind::Read(inner) | TypeKind::Write(inner) => self.resolve_type(inner),
            TypeKind::Option(inner) => {
                // Two absences cannot be told apart in JSON, and the language
                // keeps the same rule everywhere.
                if matches!(inner.kind, TypeKind::Option(_)) {
                    self.error(
                        "T033",
                        "nested `Option<Option<T>>` is not representable; use an enum with three cases",
                        ty.span,
                    );
                }
                Ty::option(self.resolve_type(inner))
            }
            TypeKind::Tuple(items) => {
                if items.is_empty() {
                    Ty::Unit
                } else {
                    Ty::Tuple(items.iter().map(|t| self.resolve_type(t)).collect())
                }
            }
            TypeKind::Array(inner, length) => {
                Ty::Array(Box::new(self.resolve_type(inner)), *length)
            }
            TypeKind::Slice(inner) => Ty::Slice(Box::new(self.resolve_type(inner))),
            TypeKind::Map(key, value) => Ty::Map(
                Box::new(self.resolve_type(key)),
                Box::new(self.resolve_type(value)),
            ),
            TypeKind::Function {
                params,
                ret,
                throws,
            } => {
                let mut errors = BTreeSet::new();
                for error in throws {
                    match self.resolve_type(error) {
                        Ty::Named(name)
                            if self.enums.contains_key(&name) || is_builtin_error(&name) =>
                        {
                            errors.insert(name);
                        }
                        other => self.error(
                            "E020",
                            format!("`throws` requires an enum error type, found `{other}`"),
                            error.span,
                        ),
                    }
                }
                Ty::Function(
                    params.iter().map(|t| self.resolve_type(t)).collect(),
                    Box::new(self.resolve_type(ret)),
                    errors,
                )
            }
            TypeKind::Dyn(_) => {
                self.error(
                    "T091",
                    "trait objects (`dyn`) are parsed but not implemented yet",
                    ty.span,
                );
                Ty::Unknown
            }
            TypeKind::Path { path, args } => self.resolve_path_type(path, args, ty.span),
        }
    }

    fn resolve_path_type(&mut self, path: &[String], args: &[TypeExpr], span: Span) -> Ty {
        let name = path.last().cloned().unwrap_or_default();
        if self.generic_names.contains(&name) {
            return Ty::Unknown;
        }
        match name.as_str() {
            "Unit" => Ty::Unit,
            "Int" => Ty::Int,
            "Float" => Ty::Float,
            "Bool" => Ty::Bool,
            "Char" => Ty::Char,
            "Text" => Ty::Text,
            "Bytes" => Ty::Bytes,
            "Any" => Ty::Unknown,
            "Option" => {
                if args.len() != 1 {
                    self.error(
                        "T008",
                        format!("`Option` takes one type argument, found {}", args.len()),
                        span,
                    );
                    return Ty::Unknown;
                }
                Ty::option(self.resolve_type(&args[0]))
            }
            "Result" => {
                if args.len() != 2 {
                    self.error(
                        "T008",
                        format!("`Result` takes two type arguments, found {}", args.len()),
                        span,
                    );
                    return Ty::Unknown;
                }
                let inner = self.resolve_type(&args[0]);
                let error_ty = self.resolve_type(&args[1]);
                let errors = match error_ty {
                    Ty::Named(name) if self.enums.contains_key(&name) => BTreeSet::from([name]),
                    Ty::ErrorSet(set) => set,
                    Ty::Unknown => BTreeSet::new(),
                    other => {
                        self.error(
                            "E020",
                            format!("`Result`'s error type must be an enum, found `{other}`"),
                            args[1].span,
                        );
                        BTreeSet::new()
                    }
                };
                Ty::result(inner, errors)
            }
            "List" => {
                if args.len() != 1 {
                    self.error(
                        "T008",
                        format!("`List` takes one type argument, found {}", args.len()),
                        span,
                    );
                    return Ty::Unknown;
                }
                Ty::list(self.resolve_type(&args[0]))
            }
            "Map" => {
                if args.len() != 2 {
                    self.error(
                        "T008",
                        format!("`Map` takes two type arguments, found {}", args.len()),
                        span,
                    );
                    return Ty::Unknown;
                }
                Ty::Map(
                    Box::new(self.resolve_type(&args[0])),
                    Box::new(self.resolve_type(&args[1])),
                )
            }
            "Set" => {
                self.error(
                    "T091",
                    "`Set` is not implemented yet; use `Map<K, Bool>`",
                    span,
                );
                Ty::Unknown
            }
            "Range" => Ty::Range,
            "Json" => Ty::Json,
            "JsonError" => Ty::Named("JsonError".into()),
            _ => {
                if let Some(alias) = self.aliases.get(&name).cloned() {
                    if !args.is_empty() {
                        self.error(
                            "T008",
                            "generic type arguments on an alias are not implemented yet",
                            span,
                        );
                    }
                    return alias;
                }
                if let Some(cap) = capability(&name) {
                    return cap;
                }
                if self.structs.contains_key(&name) {
                    if !args.is_empty() {
                        self.error(
                            "T090",
                            "generic type arguments are not implemented yet",
                            span,
                        );
                    }
                    return Ty::Named(name);
                }
                if self.enums.contains_key(&name) {
                    if !args.is_empty() {
                        self.error(
                            "T090",
                            "generic type arguments are not implemented yet",
                            span,
                        );
                    }
                    return Ty::Named(name);
                }
                self.error("T010", format!("unknown type `{}`", path.join(".")), span);
                Ty::Unknown
            }
        }
    }

    fn expect(&mut self, actual: &Ty, expected: &Ty, span: Span) {
        if actual == expected
            || *actual == Ty::Unknown
            || *expected == Ty::Unknown
            || *actual == Ty::Never
        {
            return;
        }
        if self.implicit_conversion_allowed(actual, expected) {
            self.record_conversion(span, actual, expected);
            return;
        }
        if self.record_fits_struct(actual, expected) {
            return;
        }
        // A function that can fail with fewer errors is usable where a wider
        // error set is expected (spec 02 S-11). Parameters and result stay
        // invariant in v0.2.
        if let (
            Ty::Function(actual_params, actual_ret, actual_errors),
            Ty::Function(expected_params, expected_ret, expected_errors),
        ) = (actual, expected)
        {
            if actual_params == expected_params
                && actual_ret == expected_ret
                && actual_errors.is_subset(expected_errors)
            {
                return;
            }
        }
        self.error(
            "T030",
            format!("expected `{expected}`, found `{actual}`"),
            span,
        );
    }

    fn unify(&mut self, left: Ty, right: Ty, span: Span) -> Ty {
        if left == right {
            return left;
        }
        if left == Ty::Never {
            return right;
        }
        if right == Ty::Never {
            return left;
        }
        if left == Ty::Unknown {
            return right;
        }
        if right == Ty::Unknown {
            return left;
        }
        self.error(
            "T030",
            format!("branches have different types: `{left}` and `{right}`"),
            span,
        );
        left
    }

    // ------------------------------------------------------------------
    // Function bodies
    // ------------------------------------------------------------------

    fn check_bodies(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            if let ItemKind::Function(function) = &item.kind {
                let saved = self.enter_attributes(&item.attributes);
                if item.attributes.iter().any(|attribute| attribute.is("test"))
                    && !function.params.is_empty()
                {
                    self.error(
                        "T008",
                        "a `@test` function must take no parameters",
                        function.name_span,
                    );
                }
                self.check_function(function, None);
                self.leave_attributes(saved);
            }
        }
        for item in &program.items {
            if let ItemKind::Extend(decl) = &item.kind {
                let saved = self.enter_attributes(&item.attributes);
                let receiver = self.resolve_type(&decl.target);
                for method in &decl.methods {
                    let method_saved = self.enter_attributes(&method.attributes);
                    self.check_function(method, Some(&receiver));
                    self.leave_attributes(method_saved);
                }
                self.leave_attributes(saved);
            }
        }
    }

    fn check_function(&mut self, function: &FnDecl, receiver: Option<&Ty>) {
        let sig = if let Some(receiver) = receiver {
            let target = receiver.base_name();
            self.methods
                .get(&(target, function.name.clone()))
                .cloned()
                .unwrap_or_else(|| self.signature(function, Some(receiver)))
        } else {
            self.fns
                .get(&function.name)
                .cloned()
                .unwrap_or_else(|| self.signature(function, None))
        };
        self.scopes.clear();
        self.push_scope();
        self.return_ty = sig.ret.clone();
        self.errors = sig.errors.clone();
        self.pure = sig.pure;
        self.loop_depth = 0;
        self.labels.clear();
        self.caught = 0;
        self.iter_roots.clear();
        for param in &sig.params {
            self.declare(&param.name, param.ty.clone(), param.mode == Mode::Write);
        }
        // Default arguments are checked in the function's own scope.
        for (index, param) in function.params.iter().enumerate() {
            if let Some(default) = &param.default {
                if let Some(info) = sig.params.get(index) {
                    let ty = self.check_expr(default, Some(&info.ty));
                    self.expect(&ty, &info.ty, default.span);
                }
            }
        }
        for contract in &function.requires {
            let ty = self.check_expr(contract, Some(&Ty::Bool));
            self.expect(&ty, &Ty::Bool, contract.span);
        }
        for contract in &function.ensures {
            self.declare("result", self.return_ty.clone(), false);
            let ty = self.check_expr(contract, Some(&Ty::Bool));
            self.expect(&ty, &Ty::Bool, contract.span);
        }
        let body_ty = match &function.body {
            FnBody::Block(block) => self.check_block(block, Some(&self.return_ty.clone())),
            FnBody::Expr(expr) => {
                let expected = self.return_ty.clone();
                let ty = self.check_expr(expr, Some(&expected));
                self.expect(&ty, &expected, expr.span);
                ty
            }
        };
        let ret = self.return_ty.clone();
        if body_ty != Ty::Never {
            if self.implicit_conversion_allowed(&body_ty, &ret) {
                let tail_span = match &function.body {
                    FnBody::Block(block) => block.tail.as_ref().map(|expr| expr.span),
                    FnBody::Expr(expr) => Some(expr.span),
                };
                if let Some(span) = tail_span {
                    self.record_conversion(span, &body_ty, &ret);
                }
            }
            self.expect(&body_ty, &ret, function.span);
        }
        self.pop_scope();
    }

    fn check_block(&mut self, block: &Block, expected: Option<&Ty>) -> Ty {
        let saved = self.enter_attributes(&block.attributes);
        self.push_scope();
        for statement in &block.statements {
            self.check_stmt(statement);
        }
        let ty = match &block.tail {
            Some(expr) => self.check_expr(expr, expected),
            None => Ty::Unit,
        };
        self.pop_scope();
        self.leave_attributes(saved);
        ty
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        let saved = self.enter_attributes(&stmt.attributes);
        self.check_stmt_inner(stmt);
        self.leave_attributes(saved);
    }

    fn check_stmt_inner(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let {
                pattern,
                ty,
                value,
                mutable,
            } => {
                let expected = ty.as_ref().map(|annotation| self.resolve_type(annotation));
                let value_ty = self.check_expr(value, expected.as_ref());
                self.consume(value);
                let target = expected.unwrap_or(value_ty.clone());
                if target == Ty::Unknown {
                    self.error(
                        "T033",
                        "cannot infer the type of this binding; add a type annotation",
                        stmt.span,
                    );
                }
                self.expect(&value_ty, &target, value.span);
                self.check_pattern(pattern, &target, *mutable);
            }
            StmtKind::Var {
                name,
                name_span,
                ty,
                value,
            } => {
                let annotation = ty.as_ref().map(|annotation| self.resolve_type(annotation));
                let target = if let Some(value) = value {
                    let value_ty = self.check_expr(value, annotation.as_ref());
                    self.consume(value);
                    let target = annotation.clone().unwrap_or(value_ty.clone());
                    self.expect(&value_ty, &target, value.span);
                    target
                } else if let Some(annotation) = annotation {
                    if !self.has_default_value(&annotation) {
                        self.error(
                            "T033",
                            format!(
                                "`{annotation}` has no default value; add an initializer (a capability cannot be created in source)"
                            ),
                            *name_span,
                        );
                    }
                    annotation
                } else {
                    self.error(
                        "T033",
                        "a `var` without an initializer needs a type annotation",
                        *name_span,
                    );
                    Ty::Unknown
                };
                self.declare(name, target, true);
            }
            StmtKind::Assign { place, op, value } => {
                if let Some(root) = place_root(place) {
                    if self.iter_roots.iter().any(|active| active == &root) {
                        self.error(
                            "M030",
                            format!(
                                "`{root}` is being mutated while it is iterated; change the loop variable instead of the collection"
                            ),
                            place.span,
                        );
                    }
                }
                let place_ty = self.check_place(place);
                let value_ty = self.check_expr(value, Some(&place_ty));
                self.expect(&value_ty, &place_ty, value.span);
                self.consume(value);
                if *op != AssignOp::Assign {
                    if !place_ty.is_numeric()
                        && !matches!(
                            op,
                            AssignOp::BitAnd
                                | AssignOp::BitOr
                                | AssignOp::BitXor
                                | AssignOp::Shl
                                | AssignOp::Shr
                        )
                    {
                        self.error(
                            "T030",
                            format!("`{op:?}` needs a numeric place, found `{place_ty}`"),
                            place.span,
                        );
                    }
                }
                if !self.is_mutable_place(place) {
                    self.error(
                        "M020",
                        "cannot assign through an immutable binding; declare it with `var`",
                        place.span,
                    );
                }
                self.reset_moved(place);
            }
            StmtKind::Expr(expr) => {
                self.check_expr(expr, None);
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    let expected = self.return_ty.clone();
                    let ty = self.check_expr(value, Some(&expected));
                    self.expect(&ty, &expected, value.span);
                    self.consume(value);
                } else {
                    let expected = self.return_ty.clone();
                    self.expect(&Ty::Unit, &expected, stmt.span);
                }
            }
            StmtKind::Throw(value) => {
                self.check_throw(value, stmt.span);
            }
            StmtKind::Break { label, value } => {
                self.check_break(label.as_deref(), value.as_ref(), stmt.span);
            }
            StmtKind::Continue { label } => {
                self.check_continue(label.as_deref(), stmt.span);
            }
            StmtKind::Defer(block) => {
                let ty = self.check_block(block, Some(&Ty::Unit));
                self.expect(&ty, &Ty::Unit, block.span);
            }
            StmtKind::Region { block, .. } | StmtKind::Scope { block } => {
                self.check_block(block, Some(&Ty::Unit));
            }
            StmtKind::Item(_) => {}
        }
    }

    fn check_break(&mut self, label: Option<&str>, value: Option<&Expr>, span: Span) {
        if self.loop_depth == 0 {
            self.error("T050", "`break` outside a loop", span);
            return;
        }
        if let Some(label) = label {
            if !self.labels.iter().any(|known| known == label) {
                self.error("T050", format!("unknown loop label `'{label}`"), span);
            }
        }
        if let Some(value) = value {
            self.error(
                "T093",
                "`break` with a value is parsed but not implemented yet",
                value.span,
            );
            self.check_expr(value, None);
        }
    }

    fn check_continue(&mut self, label: Option<&str>, span: Span) {
        if self.loop_depth == 0 {
            self.error("T050", "`continue` outside a loop", span);
            return;
        }
        if let Some(label) = label {
            if !self.labels.iter().any(|known| known == label) {
                self.error("T050", format!("unknown loop label `'{label}`"), span);
            }
        }
    }

    /// The error set an expression can raise. The binding of `catch` needs it
    /// because a `throws` call now has its ordinary type, not a `Result`.
    fn error_set_of(&self, expr: &Expr) -> BTreeSet<String> {
        let mut errors = BTreeSet::new();
        match &expr.kind {
            ExprKind::Call { callee, .. } => {
                if let ExprKind::Path(segments) = &callee.kind {
                    if segments.len() == 1 {
                        if let Some(sig) = self.fns.get(&segments[0]) {
                            errors.extend(sig.errors.iter().cloned());
                        } else if let Some(var) = self.lookup(&segments[0]) {
                            if let Ty::Function(_, _, function_errors) = &var.ty {
                                errors.extend(function_errors.iter().cloned());
                            }
                        }
                    }
                }
            }
            ExprKind::GenericCall { path, .. } => {
                // `Json.decode<T>` and the other generic builtins return a
                // `Result`, so `catch` reads their type directly.
                let _ = path;
            }
            ExprKind::MethodCall { receiver, name, .. } => {
                if let Some(ty) = self.expr_types.get(&receiver.span.start) {
                    if let Some(sig) = self.methods.get(&(ty.base_name(), name.clone())) {
                        errors.extend(sig.errors.iter().cloned());
                    }
                }
            }
            ExprKind::Try(inner) => {
                errors.extend(self.error_set_of(inner));
            }
            ExprKind::Unsafe(block) => {
                if let Some(tail) = &block.tail {
                    errors.extend(self.error_set_of(tail));
                }
            }
            ExprKind::Throw(value) => {
                if let Some(Ty::Named(name)) = self.expr_types.get(&value.span.start) {
                    errors.insert(name.clone());
                }
            }
            ExprKind::If {
                then_block,
                else_branch,
                ..
            }
            | ExprKind::IfLet {
                then_block,
                else_branch,
                ..
            } => {
                if let Some(tail) = &then_block.tail {
                    errors.extend(self.error_set_of(tail));
                }
                if let Some(branch) = else_branch {
                    errors.extend(self.error_set_of(branch));
                }
            }
            ExprKind::Block(block) => {
                for statement in &block.statements {
                    match &statement.kind {
                        StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } => {
                            errors.extend(self.error_set_of(value));
                        }
                        StmtKind::Var {
                            value: Some(value), ..
                        } => errors.extend(self.error_set_of(value)),
                        StmtKind::Expr(expr) | StmtKind::Return(Some(expr)) => {
                            errors.extend(self.error_set_of(expr));
                        }
                        StmtKind::Throw(value) => {
                            if let Some(Ty::Named(name)) = self.expr_types.get(&value.span.start) {
                                errors.insert(name.clone());
                            }
                        }
                        StmtKind::Defer(inner)
                        | StmtKind::Region { block: inner, .. }
                        | StmtKind::Scope { block: inner } => {
                            let synthetic = Expr::new(ExprKind::Block(inner.clone()), inner.span);
                            errors.extend(self.error_set_of(&synthetic));
                        }
                        _ => {}
                    }
                }
                if let Some(tail) = &block.tail {
                    errors.extend(self.error_set_of(tail));
                }
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    errors.extend(self.error_set_of(&arm.body));
                }
            }
            _ => {}
        }
        errors
    }

    fn check_throw(&mut self, value: &Expr, span: Span) {
        let ty = self.check_expr(value, None);
        self.consume(value);
        match &ty {
            Ty::Named(name) => {
                if !self.errors.contains(name) {
                    let declared = if self.errors.is_empty() {
                        "no errors".to_string()
                    } else {
                        self.errors.iter().cloned().collect::<Vec<_>>().join(", ")
                    };
                    self.error(
                        "E021",
                        format!(
                            "`{name}` is not in this function's error set ({declared}); add `throws {name}`"
                        ),
                        span,
                    );
                }
            }
            Ty::Unknown => {}
            other => self.error(
                "E020",
                format!("can only throw an enum error value, found `{other}`"),
                span,
            ),
        }
    }

    // ------------------------------------------------------------------
    // Places, moves and patterns
    // ------------------------------------------------------------------

    fn check_place(&mut self, expr: &Expr) -> Ty {
        match &expr.kind {
            ExprKind::Path(segments) if segments.len() == 1 => {
                let name = &segments[0];
                let variable = self.lookup(name).map(|var| (var.ty.clone(), var.moved));
                let Some((ty, moved)) = variable else {
                    self.error(
                        "T011",
                        format!("unknown name `{name}` in this scope"),
                        expr.span,
                    );
                    return Ty::Unknown;
                };
                if moved {
                    self.error(
                        "M010",
                        format!("`{name}` is used after it was moved"),
                        expr.span,
                    );
                }
                ty
            }
            ExprKind::Field { base, name } => {
                let base_ty = self.check_expr(base, None);
                self.field_type(&base_ty, name, expr.span)
            }
            ExprKind::Index { base, index } => {
                let base_ty = self.check_expr(base, None);
                let index_ty = self.check_expr(index, None);
                match base_ty {
                    Ty::List(inner) | Ty::Array(inner, _) | Ty::Slice(inner) => {
                        self.expect(&index_ty, &Ty::Int, index.span);
                        *inner
                    }
                    Ty::Map(key, value) => {
                        self.expect(&index_ty, &key, index.span);
                        *value
                    }
                    Ty::Json => Ty::option(Ty::Json),
                    other => {
                        self.error("T030", format!("`{other}` cannot be indexed"), expr.span);
                        Ty::Unknown
                    }
                }
            }
            _ => {
                self.error(
                    "T020",
                    "this expression is not a place; only names, fields and indexes can be assigned",
                    expr.span,
                );
                Ty::Unknown
            }
        }
    }

    fn record_fits_struct(&self, actual: &Ty, expected: &Ty) -> bool {
        match (actual, expected) {
            (Ty::Record(fields), Ty::Named(name)) => match self.structs.get(name) {
                Some(info) => {
                    info.fields.len() == fields.len()
                        && info.fields.iter().all(|field| {
                            fields
                                .iter()
                                .any(|(name, ty)| name == &field.name && ty == &field.ty)
                        })
                }
                None => false,
            },
            _ => false,
        }
    }

    fn field_type(&mut self, base_ty: &Ty, name: &str, span: Span) -> Ty {
        match base_ty {
            Ty::Json => Ty::option(Ty::Json),
            Ty::Record(fields) => {
                if let Some((_, ty)) = fields.iter().find(|(field, _)| field == name) {
                    return ty.clone();
                }
                let known = fields
                    .iter()
                    .map(|(field, _)| field.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.error(
                    "T021",
                    format!("the record has no field `{name}`; fields are: {known}"),
                    span,
                );
                Ty::Unknown
            }
            Ty::Named(type_name) => {
                if let Some(info) = self.structs.get(type_name) {
                    if let Some(field) = info.fields.iter().find(|f| f.name == name) {
                        return field.ty.clone();
                    }
                }
                self.error("T021", format!("`{base_ty}` has no field `{name}`"), span);
                Ty::Unknown
            }
            Ty::Tuple(items) => {
                if let Ok(index) = name.parse::<usize>() {
                    if let Some(item) = items.get(index) {
                        return item.clone();
                    }
                }
                self.error("T021", format!("`{base_ty}` has no field `{name}`"), span);
                Ty::Unknown
            }
            _ => {
                self.error("T021", format!("`{base_ty}` has no fields"), span);
                Ty::Unknown
            }
        }
    }

    /// Copy semantics follow the specification: scalars are copied, COW
    /// containers behave as values, and a product or sum type is copyable when
    /// every field is copyable. Affine resource types (absent from this
    /// milestone) are the only non-copyable values.
    fn is_copy_ty(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Unit
            | Ty::Never
            | Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Char
            | Ty::Text
            | Ty::Bytes
            | Ty::Range
            | Ty::Capability(_)
            | Ty::Function(_, _, _)
            | Ty::ErrorSet(_)
            | Ty::Slice(_)
            | Ty::Json
            | Ty::Unknown => true,
            Ty::Record(fields) => fields.iter().all(|(_, ty)| self.is_copy_ty(ty)),
            Ty::List(inner) => self.is_copy_ty(inner),
            Ty::Map(key, value) => self.is_copy_ty(key) && self.is_copy_ty(value),
            Ty::Option(inner) => self.is_copy_ty(inner),
            Ty::Result(inner, _) => self.is_copy_ty(inner),
            Ty::Tuple(items) => items.iter().all(|item| self.is_copy_ty(item)),
            Ty::Array(inner, _) => self.is_copy_ty(inner),
            Ty::Named(name) => {
                if let Some(info) = self.structs.get(name) {
                    info.fields.iter().all(|field| self.is_copy_ty(&field.ty))
                } else if let Some(info) = self.enums.get(name) {
                    info.variants.iter().all(|variant| {
                        variant
                            .fields
                            .iter()
                            .all(|field| self.is_copy_ty(&field.ty))
                    })
                } else {
                    true
                }
            }
        }
    }

    fn has_default_value(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Unit
            | Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Char
            | Ty::Text
            | Ty::Bytes
            | Ty::Range
            | Ty::List(_)
            | Ty::Map(_, _)
            | Ty::Option(_) => true,
            Ty::Tuple(items) => items.iter().all(|item| self.has_default_value(item)),
            Ty::Array(inner, _) => self.has_default_value(inner),
            _ => false,
        }
    }

    fn is_mutable_place(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Path(segments) if segments.len() == 1 => self
                .lookup(&segments[0])
                .map(|var| var.mutable && !var.moved)
                .unwrap_or(false),
            ExprKind::Field { base, .. } => self.is_mutable_place(base),
            ExprKind::Index { base, .. } => self.is_mutable_place(base),
            _ => false,
        }
    }

    fn consume(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Path(segments) if segments.len() == 1 => {
                let name = &segments[0];
                let ty = self.lookup(name).map(|var| var.ty.clone());
                if let Some(ty) = ty {
                    if !self.is_copy_ty(&ty) {
                        if let Some(var) = self.lookup_mut(name) {
                            if !var.moved {
                                var.moved = true;
                            }
                        }
                    }
                }
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.consume(item);
                }
            }
            ExprKind::StructLit { fields, .. } => {
                for (_, value) in fields {
                    self.consume(value);
                }
            }
            _ => {}
        }
    }

    fn reset_moved(&mut self, expr: &Expr) {
        if let ExprKind::Path(segments) = &expr.kind {
            if segments.len() == 1 {
                if let Some(var) = self.lookup_mut(&segments[0]) {
                    var.moved = false;
                }
            }
        }
    }

    fn check_pattern(&mut self, pattern: &Pattern, ty: &Ty, mutable: bool) {
        match &pattern.kind {
            PatternKind::Wildcard => {}
            PatternKind::Binding { name, sub } => {
                self.declare(name, ty.clone(), mutable);
                if let Some(sub) = sub {
                    self.check_pattern(sub, ty, mutable);
                }
            }
            PatternKind::Literal(literal) => {
                self.check_pattern_literal(literal, ty, pattern.span);
            }
            PatternKind::Range { start, end, .. } => {
                if !ty.is_integer() {
                    self.error(
                        "T030",
                        format!("a range pattern needs `Int`, found `{ty}`"),
                        pattern.span,
                    );
                }
                self.check_pattern_literal(start, &Ty::Int, pattern.span);
                self.check_pattern_literal(end, &Ty::Int, pattern.span);
            }
            PatternKind::Tuple(items) => {
                if let Ty::Tuple(types) = ty {
                    if types.len() != items.len() {
                        self.error(
                            "T030",
                            format!(
                                "pattern has {} elements, but `{ty}` has {}",
                                items.len(),
                                types.len()
                            ),
                            pattern.span,
                        );
                    }
                    for (item, item_ty) in items.iter().zip(types.iter()) {
                        self.check_pattern(item, item_ty, mutable);
                    }
                } else {
                    self.error(
                        "T030",
                        format!("tuple pattern does not match `{ty}`"),
                        pattern.span,
                    );
                }
            }
            PatternKind::Enum {
                path,
                variant,
                fields,
                named,
                ..
            } => {
                self.check_enum_pattern(path.as_deref(), variant, fields, named, ty, pattern.span);
            }
            PatternKind::Struct { path, fields, rest } => {
                self.check_struct_pattern(path, fields, *rest, ty, pattern.span);
            }
        }
    }

    fn check_pattern_literal(&mut self, literal: &PatternLiteral, ty: &Ty, span: Span) {
        let literal_ty = match literal {
            PatternLiteral::Int(_) => Ty::Int,
            PatternLiteral::Float(_) => Ty::Float,
            PatternLiteral::Bool(_) => Ty::Bool,
            PatternLiteral::Text(_) => Ty::Text,
            PatternLiteral::Char(_) => Ty::Char,
        };
        if *ty != Ty::Unknown && literal_ty != *ty {
            // An integer literal can match a distinct Int wrapper only through
            // its constructor, not directly.
            self.error(
                "T030",
                format!("pattern of type `{literal_ty}` does not match `{ty}`"),
                span,
            );
        }
    }

    fn enum_variant(&mut self, type_name: &str, variant: &str, span: Span) -> Option<VariantInfo> {
        if type_name == "Option" {
            return match variant {
                "Some" => Some(VariantInfo {
                    name: "Some".into(),
                    fields: vec![FieldInfo {
                        name: "0".into(),
                        ty: Ty::Unknown,
                        has_default: false,
                        public: true,
                    }],
                }),
                "None" => Some(VariantInfo {
                    name: "None".into(),
                    fields: Vec::new(),
                }),
                _ => None,
            };
        }
        if type_name == "Result" {
            return match variant {
                "Ok" => Some(VariantInfo {
                    name: "Ok".into(),
                    fields: vec![FieldInfo {
                        name: "0".into(),
                        ty: Ty::Unknown,
                        has_default: false,
                        public: true,
                    }],
                }),
                "Err" => Some(VariantInfo {
                    name: "Err".into(),
                    fields: vec![FieldInfo {
                        name: "0".into(),
                        ty: Ty::Unknown,
                        has_default: false,
                        public: true,
                    }],
                }),
                _ => None,
            };
        }
        match self.enums.get(type_name).and_then(|info| {
            info.variants
                .iter()
                .find(|candidate| candidate.name == variant)
                .cloned()
        }) {
            Some(variant) => Some(variant),
            None => {
                let known = self
                    .enums
                    .get(type_name)
                    .map(|info| {
                        info.variants
                            .iter()
                            .map(|v| v.name.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                self.error(
                    "T022",
                    format!("`{type_name}` has no variant `{variant}`"),
                    span,
                );
                if !known.is_empty() {
                    if let Some(last) = self.diagnostics.last_mut() {
                        last.help = Some(format!("known variants: {known}"));
                    }
                }
                None
            }
        }
    }

    fn enum_type_name(&self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Option(_) => Some("Option".into()),
            Ty::Result(_, _) => Some("Result".into()),
            Ty::Named(name) if self.enums.contains_key(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn variant_field_types(&self, scrutinee: &Ty, variant: &str) -> Vec<Ty> {
        match (scrutinee, variant) {
            (Ty::Option(inner), "Some") => vec![(**inner).clone()],
            (Ty::Option(_), "None") => vec![],
            (Ty::Result(inner, _), "Ok") => vec![(**inner).clone()],
            (Ty::Result(_, errors), "Err") => {
                if errors.len() == 1 {
                    vec![Ty::Named(errors.iter().next().cloned().unwrap_or_default())]
                } else {
                    vec![Ty::ErrorSet(errors.clone())]
                }
            }
            (Ty::Named(name), _) => self
                .enums
                .get(name)
                .and_then(|info| info.variants.iter().find(|v| v.name == variant))
                .map(|variant| variant.fields.iter().map(|f| f.ty.clone()).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn check_enum_pattern(
        &mut self,
        path: Option<&[String]>,
        variant_name: &str,
        fields: &[Pattern],
        named: &[(String, Pattern)],
        ty: &Ty,
        span: Span,
    ) {
        let (type_name, variant) = if let Some(path) = path {
            if variant_name.is_empty() {
                if path.len() == 1 {
                    match self.enum_type_name(ty) {
                        Some(name) => (name, path[0].clone()),
                        None => {
                            self.error(
                                "T030",
                                format!("cannot match an enum variant against `{ty}`"),
                                span,
                            );
                            return;
                        }
                    }
                } else {
                    let variant = path.last().cloned().unwrap_or_default();
                    (path[..path.len() - 1].join("."), variant)
                }
            } else {
                (path.join("."), variant_name.to_string())
            }
        } else {
            match self.enum_type_name(ty) {
                Some(name) => (name, variant_name.to_string()),
                None => {
                    self.error(
                        "T030",
                        format!("cannot match `.{}` against `{ty}`", variant_name),
                        span,
                    );
                    return;
                }
            }
        };
        let Some(variant_info) = self.enum_variant(&type_name, &variant, span) else {
            return;
        };
        let all_types = self.variant_field_types(ty, &variant);
        if fields.len() > all_types.len() {
            self.error(
                "T030",
                format!(
                    "variant `{variant}` has {} field(s), but the pattern has {}",
                    all_types.len(),
                    fields.len()
                ),
                span,
            );
        }
        for (index, pattern) in fields.iter().enumerate() {
            if let Some(field_ty) = all_types.get(index) {
                self.check_pattern(pattern, field_ty, false);
            }
        }
        for (name, pattern) in named {
            if let Some(field) = variant_info.fields.iter().find(|f| f.name == *name) {
                self.check_pattern(pattern, &field.ty, false);
            } else {
                self.error(
                    "T030",
                    format!("variant `{variant}` has no field `{name}`"),
                    pattern.span,
                );
            }
        }
    }

    fn check_struct_pattern(
        &mut self,
        path: &[String],
        fields: &[(String, Pattern)],
        rest: bool,
        ty: &Ty,
        span: Span,
    ) {
        if path.len() >= 2 {
            // `Shape.Rect { width, height }` matches an enum variant.
            let variant = path.last().cloned().unwrap_or_default();
            let type_name = path[..path.len() - 1].join(".");
            let Some(info) = self.enum_variant(&type_name, &variant, span) else {
                return;
            };
            for (name, pattern) in fields {
                if let Some(field) = info.fields.iter().find(|f| f.name == *name) {
                    self.check_pattern(pattern, &field.ty, false);
                } else {
                    self.error(
                        "T030",
                        format!("variant `{variant}` has no field `{name}`"),
                        pattern.span,
                    );
                }
            }
            return;
        }
        let type_name = path.first().cloned().unwrap_or_default();
        let info = if let Ty::Named(name) = ty {
            self.structs.get(name).cloned()
        } else {
            None
        };
        let Some(info) = info else {
            self.error(
                "T030",
                format!("struct pattern does not match `{ty}`"),
                span,
            );
            return;
        };
        let mut seen = HashSet::new();
        for (name, pattern) in fields {
            seen.insert(name.clone());
            if let Some(field) = info.fields.iter().find(|f| f.name == *name) {
                self.check_pattern(pattern, &field.ty, false);
            } else {
                self.error(
                    "T030",
                    format!("`{type_name}` has no field `{name}`"),
                    pattern.span,
                );
            }
        }
        if !rest {
            let missing = info
                .fields
                .iter()
                .filter(|f| !seen.contains(&f.name))
                .map(|f| f.name.clone())
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                self.error(
                    "T030",
                    format!(
                        "pattern for `{type_name}` is missing field(s): {}; add `..` to ignore them",
                        missing.join(", ")
                    ),
                    span,
                );
            }
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    fn check_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Ty {
        let ty = self.check_expr_inner(expr, expected);
        self.expr_types.insert(expr.span.start, ty.clone());
        ty
    }

    fn check_expr_inner(&mut self, expr: &Expr, expected: Option<&Ty>) -> Ty {
        match &expr.kind {
            // Morrow has no implicit numeric conversion, including for
            // literals: an `Int` literal stays `Int` even where a `Float` is
            // expected, and `expect` reports the mismatch. Otherwise the
            // recorded type and the runtime value would disagree.
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Float(_) => Ty::Float,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Char(_) => Ty::Char,
            ExprKind::Bytes(_) => Ty::Bytes,
            ExprKind::Text(parts) => {
                for part in parts {
                    if let TextPart::Expr { expr, .. } = part {
                        self.check_expr(expr, None);
                    }
                }
                Ty::Text
            }
            ExprKind::Tuple(items) => {
                let expected_items = match expected {
                    Some(Ty::Tuple(types)) if types.len() == items.len() => Some(types),
                    _ => None,
                };
                let types = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        self.check_expr(item, expected_items.and_then(|t| t.get(index)))
                    })
                    .collect();
                Ty::Tuple(types)
            }
            ExprKind::Array(items) => {
                let (element_expected, length_expected) = match expected {
                    Some(Ty::Array(inner, length)) => (Some((**inner).clone()), Some(*length)),
                    Some(Ty::List(inner)) | Some(Ty::Slice(inner)) => {
                        (Some((**inner).clone()), None)
                    }
                    _ => (None, None),
                };
                if items.is_empty() && element_expected.is_none() {
                    self.error(
                        "T033",
                        "cannot infer the element type of an empty list; add a type annotation",
                        expr.span,
                    );
                }
                let mut element_ty = element_expected.clone().unwrap_or(Ty::Unknown);
                for item in items {
                    let ty = self.check_expr(item, Some(&element_ty));
                    if element_ty == Ty::Unknown {
                        element_ty = ty;
                    } else {
                        self.expect(&ty, &element_ty, item.span);
                    }
                }
                if let Some(length) = length_expected {
                    if length != items.len() {
                        self.error(
                            "T030",
                            format!(
                                "array has {} element(s), but the type needs {length}",
                                items.len()
                            ),
                            expr.span,
                        );
                    }
                    return Ty::Array(Box::new(element_ty), length);
                }
                if matches!(expected, Some(Ty::Slice(_))) {
                    Ty::Slice(Box::new(element_ty))
                } else {
                    Ty::list(element_ty)
                }
            }
            ExprKind::Object(fields) => self.check_object_literal(fields, expected, expr.span),
            ExprKind::MapLit(entries) => self.check_map_literal(entries, expected, expr.span),
            ExprKind::Path(segments) => self.check_path_value(segments, expr.span),
            ExprKind::Variant { name, args } => {
                self.check_variant_expr(name, args, expected, expr.span)
            }
            ExprKind::Field { base, name } => {
                let base_ty = self.check_expr(base, None);
                self.field_type(&base_ty, name, expr.span)
            }
            ExprKind::Index { base, index } => {
                let base_ty = self.check_expr(base, None);
                let index_ty = self.check_expr(index, None);
                match base_ty {
                    Ty::List(inner) | Ty::Array(inner, _) | Ty::Slice(inner) => {
                        self.expect(&index_ty, &Ty::Int, index.span);
                        *inner
                    }
                    // A missing map key is not a panic: indexing gives an
                    // Option, just like `Json` indexing.
                    Ty::Map(key, value) => {
                        self.expect(&index_ty, &key, index.span);
                        Ty::option(*value)
                    }
                    Ty::Json => {
                        if index_ty != Ty::Text && index_ty != Ty::Int {
                            self.error(
                                "T030",
                                format!("a `Json` index must be Text or Int, found `{index_ty}`"),
                                index.span,
                            );
                        }
                        Ty::option(Ty::Json)
                    }
                    Ty::Named(name) if self.structs.contains_key(&name) => {
                        let fields = self.structs[&name].fields.clone();
                        match literal_text(index) {
                            Some(key) => match fields.iter().find(|field| field.name == key) {
                                Some(field) => field.ty.clone(),
                                None => {
                                    self.error(
                                        "T021",
                                        format!("`{name}` has no field `{key}`"),
                                        expr.span,
                                    );
                                    Ty::Unknown
                                }
                            },
                            None => {
                                self.error(
                                    "T030",
                                    "a record needs a fixed text key; use `.field` or a map for a runtime key",
                                    index.span,
                                );
                                Ty::Unknown
                            }
                        }
                    }
                    Ty::Record(fields) => match literal_text(index) {
                        Some(key) => match fields.iter().find(|(name, _)| name == &key) {
                            Some((_, ty)) => ty.clone(),
                            None => {
                                self.error(
                                    "T021",
                                    format!(
                                        "the record has no field `{key}`; use `.name` only for a declared field, or a map for dynamic keys"
                                    ),
                                    expr.span,
                                );
                                Ty::Unknown
                            }
                        },
                        None => {
                            self.error(
                                "T030",
                                "a record needs a fixed text key; use `.field` or a map for a runtime key",
                                index.span,
                            );
                            Ty::Unknown
                        }
                    },
                    other => {
                        self.error(
                            "T030",
                            format!("`{other}` cannot be indexed with `[]`"),
                            expr.span,
                        );
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Call { callee, args } => self.check_call(callee, args, expr.span, expected),
            ExprKind::GenericCall {
                path,
                type_args,
                args,
            } => self.check_generic_call(path, type_args, args, expr.span),
            ExprKind::MethodCall {
                receiver,
                name,
                args,
            } => self.check_method_call(receiver, name, args, expr.span),
            ExprKind::StructLit { path, fields } => {
                self.check_struct_literal(path, fields, expr.span)
            }
            ExprKind::Unary { op, expr: inner } => {
                let ty = self.check_expr(inner, None);
                match op {
                    UnOp::Neg => {
                        if !ty.is_numeric() {
                            self.error(
                                "T030",
                                format!("unary `-` needs a number, found `{ty}`"),
                                expr.span,
                            );
                        }
                    }
                    UnOp::Not => {
                        self.expect(&ty, &Ty::Bool, expr.span);
                    }
                    UnOp::BitNot => {
                        self.expect(&ty, &Ty::Int, expr.span);
                    }
                }
                ty
            }
            ExprKind::Binary { op, left, right } => self.check_binary(*op, left, right, expr.span),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let start_ty = self.check_expr(start, Some(&Ty::Int));
                let end_ty = self.check_expr(end, Some(&Ty::Int));
                self.expect(&start_ty, &Ty::Int, start.span);
                self.expect(&end_ty, &Ty::Int, end.span);
                let _ = inclusive;
                Ty::Range
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let cond_ty = self.check_expr(cond, Some(&Ty::Bool));
                self.expect(&cond_ty, &Ty::Bool, cond.span);
                let then_ty = self.check_block(then_block, expected);
                if let Some(else_branch) = else_branch {
                    let else_ty = self.check_expr(else_branch, expected);
                    self.unify(then_ty, else_ty, expr.span)
                } else {
                    self.expect(&then_ty, &Ty::Unit, then_block.span);
                    Ty::Unit
                }
            }
            ExprKind::IfLet {
                pattern,
                value,
                then_block,
                else_branch,
            } => {
                let value_ty = self.check_expr(value, None);
                self.push_scope();
                self.check_pattern(pattern, &value_ty, false);
                let then_ty = self.check_block(then_block, expected);
                self.pop_scope();
                if let Some(else_branch) = else_branch {
                    let else_ty = self.check_expr(else_branch, expected);
                    self.unify(then_ty, else_ty, expr.span)
                } else {
                    Ty::Unit
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let scrutinee_ty = self.check_expr(scrutinee, None);
                let mut result = Ty::Never;
                for arm in arms {
                    self.push_scope();
                    self.check_pattern(&arm.pattern, &scrutinee_ty, false);
                    if let Some(guard) = &arm.guard {
                        let guard_ty = self.check_expr(guard, Some(&Ty::Bool));
                        self.expect(&guard_ty, &Ty::Bool, guard.span);
                    }
                    let arm_ty = self.check_expr(&arm.body, expected);
                    self.pop_scope();
                    result = self.unify(result, arm_ty, arm.span);
                }
                self.check_match_exhaustive(&scrutinee_ty, arms, expr.span);
                if arms.is_empty() {
                    Ty::Never
                } else {
                    result
                }
            }
            ExprKind::Loop { label, block } => {
                self.enter_loop(label.as_deref(), |checker| {
                    checker.check_block(block, Some(&Ty::Unit));
                });
                Ty::Unit
            }
            ExprKind::While { label, cond, body } => {
                let cond_ty = self.check_expr(cond, Some(&Ty::Bool));
                self.expect(&cond_ty, &Ty::Bool, cond.span);
                self.enter_loop(label.as_deref(), |checker| {
                    checker.check_block(body, Some(&Ty::Unit));
                });
                Ty::Unit
            }
            ExprKind::For {
                label,
                mutable,
                pattern,
                iter,
                body,
            } => {
                let iter_ty = self.check_expr(iter, None);
                let element_ty = self.iter_element_type(&iter_ty, iter.span);
                if *mutable {
                    match &iter_ty {
                        Ty::List(_) | Ty::Array(_, _) => {}
                        other => self.error(
                            "T034",
                            format!(
                                "`for mut` needs a `List` or a fixed array, found `{other}`; iterate a map, range or text by value"
                            ),
                            iter.span,
                        ),
                    }
                    if !matches!(pattern.kind, PatternKind::Binding { .. }) {
                        self.error(
                            "T034",
                            "`for mut` binds one name; destructuring would make the write-back ambiguous",
                            pattern.span,
                        );
                    }
                    if !self.is_mutable_place(iter) {
                        self.error(
                            "M020",
                            "`for mut` needs a mutable place, such as a `var` collection or a `mut` parameter",
                            iter.span,
                        );
                    }
                }
                self.enter_loop(label.as_deref(), |checker| {
                    checker.push_scope();
                    checker.check_pattern(pattern, &element_ty, *mutable);
                    if *mutable {
                        if let Some(root) = place_root(iter) {
                            checker.iter_roots.push(root.to_string());
                        }
                    }
                    checker.check_block(body, Some(&Ty::Unit));
                    if *mutable {
                        checker.iter_roots.pop();
                    }
                    checker.pop_scope();
                });
                Ty::Unit
            }
            ExprKind::Block(block) => self.check_block(block, expected),
            ExprKind::Closure {
                params, ret, body, ..
            } => {
                let expected_params = match expected {
                    Some(Ty::Function(params, _, _)) => Some(params),
                    _ => None,
                };
                let mut param_types = Vec::new();
                self.push_scope();
                for (index, param) in params.iter().enumerate() {
                    let annotated = !matches!(
                        &param.ty.kind,
                        TypeKind::Path { path, .. } if path.first().map(String::as_str) == Some("<infer>")
                    );
                    let ty = if annotated {
                        self.resolve_type(&param.ty)
                    } else if let Some(expected_params) = expected_params {
                        expected_params.get(index).cloned().unwrap_or(Ty::Unknown)
                    } else {
                        self.error(
                            "T033",
                            "cannot infer this closure parameter type; add an annotation",
                            param.name_span,
                        );
                        Ty::Unknown
                    };
                    self.declare(&param.name, ty.clone(), false);
                    param_types.push(ty);
                }
                let ret_ty = if let Some(ret) = ret {
                    self.resolve_type(ret)
                } else if let Some(Ty::Function(_, expected_ret, _)) = expected {
                    (**expected_ret).clone()
                } else {
                    Ty::Unknown
                };
                let body_ty = self.check_expr(body, Some(&ret_ty));
                let final_ret = if ret_ty == Ty::Unknown {
                    body_ty
                } else {
                    self.expect(&body_ty, &ret_ty, body.span);
                    ret_ty
                };
                self.pop_scope();
                // A closure has no `throws` clause, so its error set is empty.
                Ty::Function(param_types, Box::new(final_ret), BTreeSet::new())
            }
            ExprKind::Try(inner) => {
                let ty = self.check_expr(inner, None);
                match ty {
                    Ty::Result(inner, errors) => {
                        // A `?` inside the expression of an enclosing `catch`
                        // is handled by that `catch`; only a `?` in its body
                        // propagates past the handler.
                        if self.caught == 0 {
                            for error in &errors {
                                if !self.errors.contains(error) {
                                    self.error(
                                        "E022",
                                        format!(
                                            "`{error}` is not in this function's error set; add `throws {error}` or use `catch`"
                                        ),
                                        expr.span,
                                    );
                                }
                            }
                        }
                        *inner
                    }
                    Ty::Option(_) => {
                        self.error(
                            "T050",
                            "`?` on `Option` is not implemented yet; use `catch` or `??`",
                            expr.span,
                        );
                        Ty::Unknown
                    }
                    // A call declared `throws` already propagates its failure,
                    // so `?` passes its ordinary value through. Anything that
                    // cannot fail has no error to propagate and is rejected.
                    other => {
                        let errors = self.error_set_of(inner);
                        if errors.is_empty() {
                            self.error(
                                "T030",
                                "`?` needs a `Result` or a call that can fail",
                                expr.span,
                            );
                            Ty::Unknown
                        } else {
                            other
                        }
                    }
                }
            }
            ExprKind::Catch {
                expr: inner,
                binding,
                block,
            } => {
                // Failures raised while the inner expression runs are handled
                // here, so they need not be in the function's error set.
                self.caught += 1;
                let ty = self.check_expr(inner, None);
                self.caught -= 1;
                let (inner_ty, errors) = match &ty {
                    Ty::Result(inner_ty, errors) => ((**inner_ty).clone(), errors.clone()),
                    other => (other.clone(), self.error_set_of(inner)),
                };
                let binding_ty = if errors.len() == 1 {
                    Ty::Named(errors.iter().next().cloned().unwrap_or_default())
                } else if errors.is_empty() {
                    Ty::Unknown
                } else {
                    Ty::ErrorSet(errors)
                };
                self.push_scope();
                self.declare(binding, binding_ty, false);
                let block_ty = self.check_block(block, expected);
                self.pop_scope();
                if block_ty == Ty::Never {
                    inner_ty
                } else {
                    self.unify(inner_ty, block_ty, expr.span)
                }
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    let expected = self.return_ty.clone();
                    let ty = self.check_expr(value, Some(&expected));
                    self.expect(&ty, &expected, value.span);
                    self.consume(value);
                }
                Ty::Never
            }
            ExprKind::Throw(value) => {
                self.check_throw(value, expr.span);
                Ty::Never
            }
            ExprKind::Break { label, value } => {
                self.check_break(label.as_deref(), value.as_deref(), expr.span);
                Ty::Never
            }
            ExprKind::Continue { label } => {
                self.check_continue(label.as_deref(), expr.span);
                Ty::Never
            }
            ExprKind::Cast { expr: inner, ty } => {
                let from = self.check_expr(inner, None);
                let to = self.resolve_type(ty);
                let valid = (from.is_numeric() && to.is_numeric())
                    || (from == Ty::Char && to == Ty::Int)
                    || (from == Ty::Int && to == Ty::Char);
                if !valid {
                    self.error("T030", format!("cannot cast `{from}` to `{to}`"), expr.span);
                }
                to
            }
            ExprKind::Unsafe(block) => self.check_block(block, expected),
        }
    }

    fn check_path_value(&mut self, segments: &[String], span: Span) -> Ty {
        // `Json.Null` is the explicit JSON null value.
        if segments.len() == 2 && segments[0] == "Json" && segments[1] == "Null" {
            return Ty::Json;
        }
        if segments.len() == 1 {
            let name = &segments[0];
            if let Some((ty, moved)) = self.lookup(name).map(|var| (var.ty.clone(), var.moved)) {
                if moved {
                    self.error("M010", format!("`{name}` is used after it was moved"), span);
                }
                return ty;
            }
            if let Some(ty) = self.consts.get(name) {
                return ty.clone();
            }
            // A function is a first-class value. Its error set is part of the
            // function type, so a later call cannot lose it.
            if let Some(sig) = self.fns.get(name) {
                return Ty::Function(
                    sig.params.iter().map(|param| param.ty.clone()).collect(),
                    Box::new(sig.ret.clone()),
                    sig.errors.clone(),
                );
            }
            self.error("T011", format!("unknown name `{name}` in this scope"), span);
            return Ty::Unknown;
        }
        // `Enum.Variant`, `Enum.Variant` with payload needs a call.
        let enum_name = segments[..segments.len() - 1].join(".");
        let variant_name = segments.last().cloned().unwrap_or_default();
        if self.enums.contains_key(&enum_name) {
            if let Some(variant) = self.enum_variant(&enum_name, &variant_name, span) {
                if !variant.fields.is_empty() {
                    self.error(
                        "T031",
                        format!(
                            "variant `{enum_name}.{variant_name}` needs {} argument(s)",
                            variant.fields.len()
                        ),
                        span,
                    );
                }
                return Ty::Named(enum_name);
            }
            return Ty::Unknown;
        }
        self.error(
            "T011",
            format!("unknown name `{}`", segments.join(".")),
            span,
        );
        Ty::Unknown
    }

    fn check_variant_expr(
        &mut self,
        name: &str,
        args: &[Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        let Some(expected) = expected else {
            self.error(
                "T030",
                format!("cannot infer the enum type of `.{name}`; add a type annotation"),
                span,
            );
            for arg in args {
                self.check_expr(arg, None);
            }
            return Ty::Unknown;
        };
        let (type_name, field_types) = match expected {
            Ty::Option(inner) => match name {
                "Some" => ("Option".to_string(), vec![(**inner).clone()]),
                "None" => ("Option".to_string(), Vec::new()),
                _ => {
                    self.error("T030", format!("`Option` has no variant `.{name}`"), span);
                    return Ty::Unknown;
                }
            },
            Ty::Result(inner, errors) => match name {
                "Ok" => ("Result".to_string(), vec![(**inner).clone()]),
                "Err" => {
                    let error_ty = if errors.len() == 1 {
                        Ty::Named(errors.iter().next().cloned().unwrap_or_default())
                    } else {
                        Ty::ErrorSet(errors.clone())
                    };
                    ("Result".to_string(), vec![error_ty])
                }
                _ => {
                    self.error("T030", format!("`Result` has no variant `.{name}`"), span);
                    return Ty::Unknown;
                }
            },
            Ty::Named(type_name) if self.enums.contains_key(type_name) => {
                let Some(variant) = self.enum_variant(type_name, name, span) else {
                    return Ty::Unknown;
                };
                (
                    type_name.clone(),
                    variant.fields.iter().map(|f| f.ty.clone()).collect(),
                )
            }
            other => {
                self.error(
                    "T030",
                    format!("`{other}` is not an enum, so `.{name}` is not a variant"),
                    span,
                );
                return Ty::Unknown;
            }
        };
        if args.len() != field_types.len() {
            self.error(
                "T031",
                format!(
                    "variant `.{name}` needs {} argument(s), found {}",
                    field_types.len(),
                    args.len()
                ),
                span,
            );
        }
        for (arg, field_ty) in args.iter().zip(field_types.iter()) {
            let ty = self.check_expr(arg, Some(field_ty));
            self.expect(&ty, field_ty, arg.span);
        }
        // Option and Result keep their arguments; a user enum is nominal.
        match expected {
            Ty::Option(_) | Ty::Result(_, _) => expected.clone(),
            _ => Ty::Named(type_name),
        }
    }

    fn check_binary(&mut self, op: BinOp, left: &Expr, right: &Expr, span: Span) -> Ty {
        match op {
            BinOp::And | BinOp::Or => {
                let left_ty = self.check_expr(left, Some(&Ty::Bool));
                let right_ty = self.check_expr(right, Some(&Ty::Bool));
                self.expect(&left_ty, &Ty::Bool, left.span);
                self.expect(&right_ty, &Ty::Bool, right.span);
                Ty::Bool
            }
            BinOp::Coalesce => {
                let left_ty = self.check_expr(left, None);
                if let Ty::Option(inner) = left_ty {
                    let right_ty = self.check_expr(right, Some(&inner));
                    self.expect(&right_ty, &inner, right.span);
                    *inner
                } else {
                    self.error(
                        "T030",
                        format!("`??` needs an `Option` on the left, found `{left_ty}`"),
                        span,
                    );
                    Ty::Unknown
                }
            }
            BinOp::Eq | BinOp::NotEq => {
                let left_ty = self.check_expr(left, None);
                let right_ty = self.check_expr(right, None);
                if self
                    .numeric_operand_types(&left_ty, &right_ty, left.span, right.span)
                    .is_none()
                {
                    self.expect(&right_ty, &left_ty, right.span);
                }
                Ty::Bool
            }
            BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                let left_ty = self.check_expr(left, None);
                let right_ty = self.check_expr(right, None);
                let ordered_ty = self
                    .numeric_operand_types(&left_ty, &right_ty, left.span, right.span)
                    .unwrap_or_else(|| {
                        self.expect(&right_ty, &left_ty, right.span);
                        left_ty.clone()
                    });
                if !ordered_ty.is_ordered() {
                    self.error("T030", format!("`{ordered_ty}` cannot be ordered"), span);
                }
                Ty::Bool
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let left_ty = self.check_expr(left, None);
                let right_ty = self.check_expr(right, None);
                let result_ty = self
                    .numeric_operand_types(&left_ty, &right_ty, left.span, right.span)
                    .unwrap_or_else(|| {
                        self.expect(&right_ty, &left_ty, right.span);
                        left_ty.clone()
                    });
                if !result_ty.is_numeric() {
                    self.error(
                        "T030",
                        format!("arithmetic needs numbers, found `{result_ty}`; use interpolation for text"),
                        span,
                    );
                }
                result_ty
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                let left_ty = self.check_expr(left, Some(&Ty::Int));
                let right_ty = self.check_expr(right, Some(&Ty::Int));
                self.expect(&left_ty, &Ty::Int, left.span);
                self.expect(&right_ty, &Ty::Int, right.span);
                Ty::Int
            }
        }
    }

    /// Promote a mixed `Int`/`Float` operand pair when implicit casts are
    /// enabled. Both `Int` operands stay `Int` (so `/` remains integer
    /// division); only a genuinely mixed pair becomes `Float`.
    fn numeric_operand_types(
        &mut self,
        left_ty: &Ty,
        right_ty: &Ty,
        left_span: Span,
        right_span: Span,
    ) -> Option<Ty> {
        if !self.leniency.implicit_casts_enabled() {
            return None;
        }
        match (left_ty, right_ty) {
            (Ty::Int, Ty::Float) => {
                self.record_conversion(left_span, left_ty, &Ty::Float);
                Some(Ty::Float)
            }
            (Ty::Float, Ty::Int) => {
                self.record_conversion(right_span, right_ty, &Ty::Float);
                Some(Ty::Float)
            }
            _ => None,
        }
    }

    fn iter_element_type(&mut self, ty: &Ty, span: Span) -> Ty {
        match ty {
            Ty::Range => Ty::Int,
            Ty::List(inner) | Ty::Slice(inner) => (**inner).clone(),
            Ty::Array(inner, _) => (**inner).clone(),
            Ty::Text => Ty::Char,
            Ty::Map(key, value) => Ty::Tuple(vec![(**key).clone(), (**value).clone()]),
            other => {
                self.error("T030", format!("`{other}` cannot be iterated"), span);
                Ty::Unknown
            }
        }
    }

    fn enter_loop(&mut self, label: Option<&str>, body: impl FnOnce(&mut Self)) {
        self.loop_depth += 1;
        if let Some(label) = label {
            self.labels.push(label.to_string());
        }
        body(self);
        if label.is_some() {
            self.labels.pop();
        }
        self.loop_depth -= 1;
    }

    // ------------------------------------------------------------------
    // Calls
    // ------------------------------------------------------------------

    fn check_call(&mut self, callee: &Expr, args: &[Arg], span: Span, expected: Option<&Ty>) -> Ty {
        if let ExprKind::Path(segments) = &callee.kind {
            if segments.len() == 1 {
                let name = &segments[0];
                if let Some(ty) = self.check_free_builtin(name, args, span) {
                    return ty;
                }
                if let Some(sig) = self.fns.get(name).cloned() {
                    return self.check_signature_call(&sig, args, span, false);
                }
                if let Some(info) = self.structs.get(name).cloned() {
                    if info.distinct {
                        if let Some(field) = info.fields.first() {
                            if args.len() != 1 {
                                self.error("T031", format!("`{name}` needs one argument"), span);
                            }
                            if let Some(arg) = args.first() {
                                let ty = self.check_expr(&arg.value, Some(&field.ty));
                                self.expect(&ty, &field.ty, arg.value.span);
                            }
                            return Ty::Named(name.clone());
                        }
                    }
                    // Product constructor with all fields in order.
                    if info.fields.len() == args.len() && !info.fields.is_empty() {
                        for (field, arg) in info.fields.iter().zip(args.iter()) {
                            let ty = self.check_expr(&arg.value, Some(&field.ty));
                            self.expect(&ty, &field.ty, arg.value.span);
                        }
                        return Ty::Named(name.clone());
                    }
                }
                // A local variable may hold a function value; call it with
                // the same rules as any other function-typed callee.
                if let Some(callee_ty) = self.lookup(name).map(|var| var.ty.clone()) {
                    return self.check_function_value_call(callee_ty, args, span);
                }
                self.error("T011", format!("unknown function `{name}`"), span);
                return Ty::Unknown;
            }
            // `Enum.Variant(...)`
            let enum_name = segments[..segments.len() - 1].join(".");
            let variant_name = segments.last().cloned().unwrap_or_default();
            if self.enums.contains_key(&enum_name) {
                if let Some(variant) = self.enum_variant(&enum_name, &variant_name, span) {
                    let field_types: Vec<Ty> =
                        variant.fields.iter().map(|f| f.ty.clone()).collect();
                    if args.len() != field_types.len() {
                        self.error(
                            "T031",
                            format!(
                                "variant `{enum_name}.{variant_name}` needs {} argument(s), found {}",
                                field_types.len(),
                                args.len()
                            ),
                            span,
                        );
                    }
                    for (arg, field_ty) in args.iter().zip(field_types.iter()) {
                        let ty = self.check_expr(&arg.value, Some(field_ty));
                        self.expect(&ty, field_ty, arg.value.span);
                    }
                    return Ty::Named(enum_name);
                }
                return Ty::Unknown;
            }
            if segments.len() == 3
                && segments[0] == "std"
                && segments[1] == "io"
                && matches!(
                    segments[2].as_str(),
                    "print"
                        | "println"
                        | "writeln"
                        | "writeLine"
                        | "eprintln"
                        | "eprint"
                        | "write"
                        | "flush"
                        | "input"
                        | "readLine"
                        | "readAll"
                )
            {
                if let Some(ty) = self.check_free_builtin(&segments[2], args, span) {
                    return ty;
                }
            }
            if let Some(ty) = self.check_static_builtin(segments, args, span, expected) {
                return ty;
            }
            self.error(
                "T011",
                format!("unknown function `{}`", segments.join(".")),
                span,
            );
            return Ty::Unknown;
        }
        let callee_ty = self.check_expr(callee, None);
        self.check_function_value_call(callee_ty, args, span)
    }

    /// Check a call through a function-typed value. The error set travels with
    /// the type, so a stored throwing function still reports its errors.
    fn check_function_value_call(&mut self, callee_ty: Ty, args: &[Arg], span: Span) -> Ty {
        if let Ty::Function(params, ret, errors) = callee_ty {
            if self.caught == 0 {
                for error in &errors {
                    if !self.errors.contains(error) {
                        self.error(
                            "E022",
                            format!(
                                "`{error}` is not in this function's error set; add `throws {error}` or use `catch`"
                            ),
                            span,
                        );
                    }
                }
            }
            if params.len() != args.len() {
                self.error(
                    "T031",
                    format!(
                        "function value needs {} argument(s), found {}",
                        params.len(),
                        args.len()
                    ),
                    span,
                );
            }
            for (arg, param) in args.iter().zip(params.iter()) {
                let ty = self.check_expr(&arg.value, Some(param));
                self.expect(&ty, param, arg.value.span);
            }
            *ret
        } else {
            self.error("T030", format!("`{callee_ty}` is not callable"), span);
            Ty::Unknown
        }
    }

    fn check_free_builtin(&mut self, name: &str, args: &[Arg], span: Span) -> Option<Ty> {
        match name {
            "print" | "println" | "writeln" | "writeLine" | "eprintln" | "eprint" | "write" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                if args.len() != 1 {
                    self.error(
                        "T031",
                        format!("`{name}` takes one argument, found {}", args.len()),
                        span,
                    );
                }
                for arg in args {
                    self.check_expr(&arg.value, None);
                }
                Some(Ty::Unit)
            }
            "flush" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot call `flush`", span);
                }
                self.no_args(args, name, span);
                Some(Ty::Unit)
            }
            "input" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot call `input`", span);
                }
                if args.len() > 1 {
                    self.error(
                        "T031",
                        format!(
                            "`input` takes at most one prompt argument, found {}",
                            args.len()
                        ),
                        span,
                    );
                }
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, arg.value.span);
                }
                for arg in args.iter().skip(1) {
                    self.check_expr(&arg.value, None);
                }
                Some(Ty::Text)
            }
            "readLine" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot call `readLine`", span);
                }
                self.no_args(args, name, span);
                Some(Ty::option(Ty::Text))
            }
            "readAll" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot call `readAll`", span);
                }
                self.no_args(args, name, span);
                Some(Ty::Text)
            }
            "panic" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot panic", span);
                }
                if args.len() != 1 {
                    self.error("T031", "`panic` takes one message argument", span);
                }
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, arg.value.span);
                }
                Some(Ty::Never)
            }
            "isolate" => {
                if self.leniency.recoverable_errors_policy() != RecoverableErrors::Isolated {
                    self.error(
                        "E023",
                        "`isolate` needs recoverable error isolation; set `recoverable_errors = \"isolated\"` or use `@leniency(\"fault-tolerant\")`",
                        span,
                    );
                }
                if args.len() != 1 {
                    self.error("T031", "`isolate` takes one closure argument", span);
                    for arg in args {
                        self.check_expr(&arg.value, None);
                    }
                    return Some(Ty::Unknown);
                }
                let arg = &args[0].value;
                if let ExprKind::Closure { params, body, .. } = &arg.kind {
                    if !params.is_empty() {
                        self.error(
                            "T031",
                            "an `isolate` closure must take no parameters",
                            arg.span,
                        );
                    }
                    // Failures raised inside an isolation boundary are captured
                    // as a Result, so they need not be in the caller's error set.
                    self.caught += 1;
                    let closure_ty = self.check_expr(arg, None);
                    self.caught -= 1;
                    let ret = match closure_ty {
                        Ty::Function(_, ret, _) => *ret,
                        _ => Ty::Unknown,
                    };
                    let errors = self.error_set_of(body);
                    if errors.is_empty() {
                        self.error(
                            "T030",
                            "`isolate` needs a closure that can fail with a declared error",
                            arg.span,
                        );
                    }
                    Some(Ty::result(ret, errors))
                } else {
                    self.check_expr(arg, None);
                    self.error(
                        "T031",
                        "`isolate` needs a closure with no parameters, such as `isolate(|| load())`",
                        arg.span,
                    );
                    Some(Ty::Unknown)
                }
            }
            "assert" => {
                if self.pure {
                    self.error("E010", "a `pure` function cannot assert", span);
                }
                if args.len() != 2 {
                    self.error("T031", "`assert` takes a condition and a message", span);
                }
                if let Some(cond) = args.first() {
                    let ty = self.check_expr(&cond.value, Some(&Ty::Bool));
                    self.expect(&ty, &Ty::Bool, cond.value.span);
                }
                if let Some(message) = args.get(1) {
                    let ty = self.check_expr(&message.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, message.value.span);
                }
                Some(Ty::Unit)
            }
            _ => None,
        }
    }

    fn check_alias_conflict(
        &mut self,
        params: &[ParamInfo],
        assigned: &[Option<usize>],
        args: &[Arg],
    ) {
        for (index, param) in params.iter().enumerate() {
            if param.mode != Mode::Write {
                continue;
            }
            let Some(arg_index) = assigned[index] else {
                continue;
            };
            let Some(root) = place_root(&args[arg_index].value) else {
                continue;
            };
            if self.iter_roots.iter().any(|active| active == &root) {
                self.error(
                    "M030",
                    format!(
                        "`{root}` is passed as a write view while it is iterated; the views would alias"
                    ),
                    args[arg_index].value.span,
                );
            }
            for (other_index, other) in args.iter().enumerate() {
                if other_index == arg_index {
                    continue;
                }
                if place_root(&other.value) == Some(root) {
                    self.error(
                        "M030",
                        format!(
                            "`{root}` is passed as a write view and also as another argument; the views would alias"
                        ),
                        other.value.span,
                    );
                }
            }
        }
    }

    fn check_signature_call(
        &mut self,
        sig: &FnSig,
        args: &[Arg],
        span: Span,
        skip_self: bool,
    ) -> Ty {
        if self.pure && !sig.pure {
            self.error(
                "E010",
                format!("a `pure` function cannot call `{}`", sig.name),
                span,
            );
        }
        if self.caught == 0 {
            for error in &sig.errors {
                if !self.errors.contains(error) {
                    self.error(
                        "E022",
                        format!(
                            "`{error}` is not in this function's error set; add `throws {error}` or use `catch`"
                        ),
                        span,
                    );
                }
            }
        }
        let offset = if skip_self { 1 } else { 0 };
        if sig.params.len() < offset {
            self.error(
                "T031",
                format!("method `{}` has no receiver", sig.name),
                span,
            );
            return sig.call_type();
        }
        let params = &sig.params[offset..];
        // Map each argument to a parameter index.
        let mut assigned: Vec<Option<usize>> = vec![None; params.len()];
        let mut next_positional = 0usize;
        let mut seen_named = false;
        for (arg_index, arg) in args.iter().enumerate() {
            let index = if let Some(name) = &arg.name {
                seen_named = true;
                match params.iter().position(|p| p.name == *name) {
                    Some(index) => Some(index),
                    None => {
                        self.error(
                            "T031",
                            format!("`{}` has no parameter named `{name}`", sig.name),
                            arg.value.span,
                        );
                        None
                    }
                }
            } else {
                if seen_named {
                    self.error(
                        "T031",
                        "a positional argument cannot follow a named argument; name it or move it before",
                        arg.value.span,
                    );
                }
                while next_positional < params.len() && assigned[next_positional].is_some() {
                    next_positional += 1;
                }
                let index = if next_positional < params.len() {
                    Some(next_positional)
                } else {
                    None
                };
                next_positional += 1;
                index
            };
            if let Some(index) = index {
                if assigned[index].is_some() {
                    self.error("T031", "argument is supplied twice", arg.value.span);
                } else {
                    assigned[index] = Some(arg_index);
                }
            }
        }
        self.check_alias_conflict(params, &assigned, args);
        for (index, param) in params.iter().enumerate() {
            let arg = assigned[index].and_then(|arg_index| args.get(arg_index));
            if let Some(arg) = arg {
                let ty = self.check_expr(&arg.value, Some(&param.ty));
                self.expect(&ty, &param.ty, arg.value.span);
                match param.mode {
                    Mode::Value => self.consume(&arg.value),
                    Mode::Read => {}
                    Mode::Write => {
                        if !self.is_mutable_place(&arg.value) {
                            self.error(
                                "M020",
                                format!(
                                    "parameter `{}` is a write view; the argument must be a mutable place",
                                    param.name
                                ),
                                arg.value.span,
                            );
                        }
                    }
                }
            } else if !param.has_default {
                self.error(
                    "T031",
                    format!("missing argument for parameter `{}`", param.name),
                    span,
                );
            }
        }
        if args.len() > params.len() {
            self.error(
                "T031",
                format!(
                    "`{}` takes {} argument(s), found {}",
                    sig.name,
                    params.len(),
                    args.len()
                ),
                span,
            );
        }
        sig.call_type()
    }

    fn check_static_builtin(
        &mut self,
        path: &[String],
        args: &[Arg],
        span: Span,
        expected: Option<&Ty>,
    ) -> Option<Ty> {
        match (
            path.first().map(String::as_str),
            path.get(1).map(String::as_str),
        ) {
            (Some("List"), Some("new")) => {
                if !args.is_empty() {
                    self.error("T031", "`List.new()` takes no arguments", span);
                }
                match expected {
                    Some(Ty::List(inner)) => Some(Ty::list((**inner).clone())),
                    _ => {
                        self.error(
                            "T033",
                            "cannot infer the element type of `List.new()`; add a type annotation",
                            span,
                        );
                        Some(Ty::list(Ty::Unknown))
                    }
                }
            }
            (Some("List"), Some("of")) => {
                let expected_element = match expected {
                    Some(Ty::List(inner)) => Some((**inner).clone()),
                    _ => None,
                };
                let mut element = expected_element.unwrap_or(Ty::Unknown);
                for arg in args {
                    let ty = self.check_expr(&arg.value, Some(&element));
                    if element == Ty::Unknown {
                        element = ty;
                    } else {
                        self.expect(&ty, &element, arg.value.span);
                    }
                }
                Some(Ty::list(element))
            }
            (Some("Map"), Some("new")) => {
                if !args.is_empty() {
                    self.error("T031", "`Map.new()` takes no arguments", span);
                }
                match expected {
                    Some(Ty::Map(key, value)) => Some(Ty::Map(key.clone(), value.clone())),
                    _ => {
                        self.error(
                            "T033",
                            "cannot infer the types of `Map.new()`; add a type annotation",
                            span,
                        );
                        Some(Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown)))
                    }
                }
            }
            (Some("Json"), Some("parse")) => {
                if args.len() != 1 {
                    self.error("T031", "`Json.parse` takes one text argument", span);
                }
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, arg.value.span);
                }
                let mut errors = BTreeSet::new();
                errors.insert("JsonError".into());
                Some(Ty::result(Ty::Json, errors))
            }
            (Some("Json"), Some("stringify")) => {
                if args.is_empty() || args.len() > 2 {
                    self.error(
                        "T031",
                        format!(
                            "`Json.stringify` takes one or two arguments, found {}",
                            args.len()
                        ),
                        span,
                    );
                }
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Json));
                    self.expect(&ty, &Ty::Json, arg.value.span);
                }
                if let Some(arg) = args.get(1) {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Bool));
                    self.expect(&ty, &Ty::Bool, arg.value.span);
                }
                let mut errors = BTreeSet::new();
                errors.insert("JsonError".into());
                Some(Ty::result(Ty::Text, errors))
            }
            (Some("Json"), Some("encode")) => {
                if args.len() != 1 {
                    self.error("T031", "`Json.encode` takes one argument", span);
                }
                if let Some(arg) = args.first() {
                    self.check_expr(&arg.value, None);
                }
                let mut errors = BTreeSet::new();
                errors.insert("JsonError".into());
                Some(Ty::result(Ty::Text, errors))
            }
            (Some("Int"), Some("parse")) => {
                if args.len() != 1 {
                    self.error("T031", "`Int.parse` takes one text argument", span);
                }
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, arg.value.span);
                }
                let mut errors = BTreeSet::new();
                errors.insert("ParseError".into());
                Some(Ty::result(Ty::Int, errors))
            }
            _ => None,
        }
    }

    fn check_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], span: Span) -> Ty {
        let receiver_ty = self.check_expr(receiver, None);
        if let Some(ty) = self.check_builtin_method(receiver, &receiver_ty, name, args, span) {
            return ty;
        }
        let base = receiver_ty.base_name();
        let key = (base.clone(), name.to_string());
        if let Some(sig) = self.methods.get(&key).cloned() {
            if self.pure && !sig.pure {
                self.error(
                    "E010",
                    format!("a `pure` function cannot call `{base}.{name}`"),
                    span,
                );
            }
            if let Some(param) = sig.params.first() {
                match param.mode {
                    Mode::Value => self.consume(receiver),
                    Mode::Read => {}
                    Mode::Write => {
                        if !self.is_mutable_place(receiver) {
                            self.error(
                                "M020",
                                format!(
                                    "`{base}.{name}` needs a write view; the receiver must be a mutable place"
                                ),
                                receiver.span,
                            );
                        }
                        if let Some(root) = place_root(receiver) {
                            for arg in args {
                                if place_root(&arg.value) == Some(root) {
                                    self.error(
                                        "M030",
                                        format!(
                                            "`{root}` is the write receiver and also another argument; the views would alias"
                                        ),
                                        arg.value.span,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            return self.check_signature_call(&sig, args, span, true);
        }
        // A structural record may use the methods of a declared type when the
        // field sets match exactly. This is the method form of the record
        // conversion rule in SYNTAX-REDESIGN.md §5.2.
        if let Ty::Record(fields) = &receiver_ty {
            if let Some(type_name) = self.struct_for_record(fields) {
                if let Some(sig) = self
                    .methods
                    .get(&(type_name.clone(), name.to_string()))
                    .cloned()
                {
                    if let Some(param) = sig.params.first() {
                        match param.mode {
                            Mode::Value => self.consume(receiver),
                            Mode::Read => {}
                            Mode::Write => {
                                if !self.is_mutable_place(receiver) {
                                    self.error(
                                        "M020",
                                        format!(
                                            "`{type_name}.{name}` needs a write view; the receiver must be a mutable place"
                                        ),
                                        receiver.span,
                                    );
                                }
                            }
                        }
                    }
                    return self.check_signature_call(&sig, args, span, true);
                }
            }
        }
        self.error(
            "T032",
            format!("`{receiver_ty}` has no method `{name}`"),
            span,
        );
        Ty::Unknown
    }

    fn struct_for_record(&self, fields: &[(String, Ty)]) -> Option<String> {
        self.structs
            .iter()
            .find(|(_, info)| {
                info.fields.len() == fields.len()
                    && info.fields.iter().all(|field| {
                        fields
                            .iter()
                            .any(|(name, ty)| name == &field.name && ty == &field.ty)
                    })
            })
            .map(|(name, _)| name.clone())
    }

    fn check_builtin_method(
        &mut self,
        receiver: &Expr,
        receiver_ty: &Ty,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let mut is_mut = false;
        let mut consumes_args = false;
        let result = match (receiver_ty, name) {
            (Ty::Text, "len") => {
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::Text, "isEmpty") => {
                self.no_args(args, name, span);
                Ty::Bool
            }
            (Ty::Text, "trim") => {
                self.no_args(args, name, span);
                Ty::Text
            }
            (Ty::Text, "toLower") | (Ty::Text, "toUpper") => {
                self.no_args(args, name, span);
                Ty::Text
            }
            (Ty::Text, "splitWhitespace") => {
                self.no_args(args, name, span);
                Ty::list(Ty::Text)
            }
            (Ty::Text, "split") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::list(Ty::Text)
            }
            (Ty::Text, "contains") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Bool
            }
            (Ty::Text, "startsWith") | (Ty::Text, "endsWith") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Bool
            }
            (Ty::Text, "replace") => {
                self.two_args(args, &Ty::Text, &Ty::Text, name, span);
                Ty::Text
            }
            (Ty::Text, "chars") => {
                self.no_args(args, name, span);
                Ty::list(Ty::Char)
            }
            (Ty::Text, "lines") => {
                self.no_args(args, name, span);
                Ty::list(Ty::Text)
            }
            (Ty::Text, "bytes") => {
                self.no_args(args, name, span);
                Ty::list(Ty::Int)
            }
            (Ty::Float, "sqrt") | (Ty::Float, "abs") => {
                self.no_args(args, name, span);
                Ty::Float
            }
            (Ty::Text, "parseInt") => {
                self.no_args(args, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("ParseError".into());
                Ty::result(Ty::Int, errors)
            }
            (Ty::List(element), "len") | (Ty::Array(element, _), "len") => {
                let _ = element;
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::List(element), "isEmpty") | (Ty::Array(element, _), "isEmpty") => {
                let _ = element;
                self.no_args(args, name, span);
                Ty::Bool
            }
            (Ty::List(element), "push") => {
                self.one_arg(args, element, name, span);
                is_mut = true;
                consumes_args = true;
                Ty::Unit
            }
            (Ty::List(element), "pop") => {
                self.no_args(args, name, span);
                is_mut = true;
                Ty::option((**element).clone())
            }
            (Ty::List(element), "get") => {
                self.one_arg(args, &Ty::Int, name, span);
                Ty::option((**element).clone())
            }
            (Ty::List(element), "first") | (Ty::List(element), "last") => {
                self.no_args(args, name, span);
                Ty::option((**element).clone())
            }
            (Ty::List(element), "retain") => {
                if args.len() != 1 {
                    self.error("T031", "`retain` takes one predicate", span);
                }
                let expected = Ty::Function(
                    vec![(**element).clone()],
                    Box::new(Ty::Bool),
                    BTreeSet::new(),
                );
                if let Some(arg) = args.first() {
                    let f_ty = self.check_expr(&arg.value, Some(&expected));
                    if let Ty::Function(_, ret, _) = &f_ty {
                        self.expect(ret, &Ty::Bool, arg.value.span);
                    }
                }
                is_mut = true;
                Ty::Unit
            }
            (Ty::List(element), "contains") => {
                self.one_arg(args, element, name, span);
                Ty::Bool
            }
            (Ty::List(_), "join") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Text
            }
            (Ty::List(element), "sort") => {
                self.no_args(args, name, span);
                if !element.is_ordered() {
                    self.error(
                        "T030",
                        format!("`sort` needs ordered elements, found `{element}`"),
                        span,
                    );
                }
                is_mut = true;
                Ty::Unit
            }
            (Ty::List(element), "sortBy") => {
                if args.len() != 1 {
                    self.error("T031", "`sortBy` takes one key function", span);
                }
                let key_ty = if let Some(arg) = args.first() {
                    let expected = Ty::Function(
                        vec![(**element).clone()],
                        Box::new(Ty::Unknown),
                        BTreeSet::new(),
                    );
                    self.check_expr(&arg.value, Some(&expected))
                } else {
                    Ty::Unknown
                };
                if let Ty::Function(_, ret, _) = &key_ty {
                    if !ret.is_ordered() && **ret != Ty::Unknown {
                        self.error(
                            "T030",
                            format!("`sortBy` key must be ordered, found `{ret}`"),
                            span,
                        );
                    }
                }
                is_mut = true;
                Ty::Unit
            }
            (Ty::List(element), "sorted") => {
                self.no_args(args, name, span);
                Ty::list((**element).clone())
            }
            (Ty::List(_element), "reverse") => {
                self.no_args(args, name, span);
                is_mut = true;
                Ty::Unit
            }
            (Ty::List(element), "sortedBy") => {
                if args.len() != 1 {
                    self.error("T031", "`sortedBy` takes one key function", span);
                }
                let expected = Ty::Function(
                    vec![(**element).clone()],
                    Box::new(Ty::Unknown),
                    BTreeSet::new(),
                );
                if let Some(arg) = args.first() {
                    let key_ty = self.check_expr(&arg.value, Some(&expected));
                    if let Ty::Function(_, ret, _) = &key_ty {
                        if !ret.is_ordered() && **ret != Ty::Unknown {
                            self.error(
                                "T030",
                                format!("`sortedBy` key must be ordered, found `{ret}`"),
                                span,
                            );
                        }
                    }
                }
                Ty::list((**element).clone())
            }
            (Ty::List(element), "map") => {
                if args.len() != 1 {
                    self.error("T031", "`map` takes one function", span);
                }
                let expected = Ty::Function(
                    vec![(**element).clone()],
                    Box::new(Ty::Unknown),
                    BTreeSet::new(),
                );
                let f_ty = args
                    .first()
                    .map(|arg| self.check_expr(&arg.value, Some(&expected)))
                    .unwrap_or(Ty::Unknown);
                match f_ty {
                    Ty::Function(_, ret, _) => Ty::list(*ret),
                    _ => Ty::list(Ty::Unknown),
                }
            }
            (Ty::List(element), "filter") => {
                if args.len() != 1 {
                    self.error("T031", "`filter` takes one predicate", span);
                }
                let expected = Ty::Function(
                    vec![(**element).clone()],
                    Box::new(Ty::Bool),
                    BTreeSet::new(),
                );
                if let Some(arg) = args.first() {
                    let f_ty = self.check_expr(&arg.value, Some(&expected));
                    if let Ty::Function(_, ret, _) = &f_ty {
                        self.expect(ret, &Ty::Bool, arg.value.span);
                    }
                }
                Ty::list((**element).clone())
            }
            (Ty::Map(key, value), "len") => {
                let _ = (key, value);
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::Map(key, value), "isEmpty") => {
                let _ = (key, value);
                self.no_args(args, name, span);
                Ty::Bool
            }
            (Ty::Map(key, value), "insert") => {
                self.two_args(args, key, value, name, span);
                is_mut = true;
                consumes_args = true;
                Ty::Unit
            }
            (Ty::Map(key, value), "get") => {
                self.one_arg(args, key, name, span);
                Ty::option((**value).clone())
            }
            (Ty::Map(key, _), "containsKey") => {
                self.one_arg(args, key, name, span);
                Ty::Bool
            }
            (Ty::Map(key, value), "remove") => {
                self.one_arg(args, key, name, span);
                is_mut = true;
                Ty::option((**value).clone())
            }
            (Ty::Map(key, _), "keys") => {
                self.no_args(args, name, span);
                Ty::list((**key).clone())
            }
            (Ty::Map(_, value), "values") => {
                self.no_args(args, name, span);
                Ty::list((**value).clone())
            }
            (Ty::Map(key, value), "sorted") => {
                self.no_args(args, name, span);
                Ty::Map(key.clone(), value.clone())
            }
            (Ty::Map(key, value), "entries") => {
                self.no_args(args, name, span);
                Ty::list(Ty::Tuple(vec![(**key).clone(), (**value).clone()]))
            }
            (Ty::Option(inner), "isSome") | (Ty::Option(inner), "isNone") => {
                let _ = inner;
                self.no_args(args, name, span);
                Ty::Bool
            }
            (Ty::Option(inner), "unwrapOr") => {
                self.one_arg(args, inner, name, span);
                (**inner).clone()
            }
            (Ty::Option(inner), "unwrap") => {
                self.no_args(args, name, span);
                (**inner).clone()
            }
            (Ty::Result(inner, _), "isOk") | (Ty::Result(inner, _), "isErr") => {
                let _ = inner;
                self.no_args(args, name, span);
                Ty::Bool
            }
            (Ty::Result(inner, _), "unwrapOr") => {
                self.one_arg(args, inner, name, span);
                (**inner).clone()
            }
            (Ty::Capability(cap), "readText") if cap == "Fs" => {
                self.one_arg(args, &Ty::Text, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("IOError".into());
                Ty::result(Ty::Text, errors)
            }
            (Ty::Capability(cap), "writeText") if cap == "Fs" => {
                self.two_args(args, &Ty::Text, &Ty::Text, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("IOError".into());
                Ty::result(Ty::Unit, errors)
            }
            (Ty::Capability(cap), "exists") if cap == "Fs" => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Bool
            }
            (Ty::Capability(cap), "exists") if cap == "Assets" => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Bool
            }
            (Ty::Capability(cap), "readText") if cap == "Assets" => {
                self.one_arg(args, &Ty::Text, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("IOError".into());
                Ty::result(Ty::Text, errors)
            }
            (Ty::Capability(cap), "entries") if cap == "Assets" => {
                self.no_args(args, name, span);
                Ty::list(Ty::Text)
            }
            (Ty::Capability(cap), "len") if cap == "Args" => {
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::Capability(cap), "get") if cap == "Args" => {
                self.one_arg(args, &Ty::Int, name, span);
                Ty::option(Ty::Text)
            }
            (Ty::Capability(cap), "nowMillis") if cap == "Clock" => {
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::Capability(cap), "readLine") if cap == "Stdin" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                self.no_args(args, name, span);
                Ty::option(Ty::Text)
            }
            (Ty::Capability(cap), "readAll") if cap == "Stdin" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                self.no_args(args, name, span);
                Ty::Text
            }
            (Ty::Capability(cap), "readText") if cap == "Stdin" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                self.no_args(args, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("IOError".into());
                Ty::result(Ty::Text, errors)
            }
            (Ty::Capability(cap), "write" | "writeLine") if cap == "Stdout" || cap == "Stderr" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                if args.len() != 1 {
                    self.error(
                        "T031",
                        format!("`{name}` takes one argument, found {}", args.len()),
                        span,
                    );
                }
                for arg in args {
                    self.check_expr(&arg.value, None);
                }
                Ty::Unit
            }
            (Ty::Capability(cap), "flush") if cap == "Stdout" || cap == "Stderr" => {
                if self.pure {
                    self.error(
                        "E010",
                        format!("a `pure` function cannot call `{name}`"),
                        span,
                    );
                }
                self.no_args(args, name, span);
                Ty::Unit
            }
            (Ty::Json, "asText") => {
                self.no_args(args, name, span);
                Ty::option(Ty::Text)
            }
            (Ty::Json, "asInt") => {
                self.no_args(args, name, span);
                Ty::option(Ty::Int)
            }
            (Ty::Json, "asFloat") => {
                self.no_args(args, name, span);
                Ty::option(Ty::Float)
            }
            (Ty::Json, "asBool") => {
                self.no_args(args, name, span);
                Ty::option(Ty::Bool)
            }
            (Ty::Json, "asArray") | (Ty::Json, "asList") => {
                self.no_args(args, name, span);
                Ty::option(Ty::list(Ty::Json))
            }
            (Ty::Json, "asObject") => {
                self.no_args(args, name, span);
                Ty::option(Ty::Map(Box::new(Ty::Text), Box::new(Ty::Json)))
            }
            (Ty::Json, "has") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::Bool
            }
            (Ty::Json, "len") => {
                self.no_args(args, name, span);
                Ty::Int
            }
            (Ty::Json, "text") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Text)
            }
            (Ty::Json, "int") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Int)
            }
            (Ty::Json, "float") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Float)
            }
            (Ty::Json, "bool") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Bool)
            }
            (Ty::Json, "array") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::list(Ty::Json))
            }
            (Ty::Json, "object") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Map(Box::new(Ty::Text), Box::new(Ty::Json)))
            }
            (Ty::Json, "at") => {
                self.one_arg(args, &Ty::Text, name, span);
                Ty::option(Ty::Json)
            }
            (Ty::Json, "require") => {
                self.one_arg(args, &Ty::Text, name, span);
                let mut errors = BTreeSet::new();
                errors.insert("JsonError".into());
                Ty::result(Ty::Json, errors)
            }
            (_, "clone") => {
                self.no_args(args, name, span);
                receiver_ty.clone()
            }
            _ => return None,
        };
        if is_mut {
            if let Some(root) = place_root(receiver) {
                if self.iter_roots.iter().any(|active| active == &root) {
                    self.error(
                        "M030",
                        format!(
                            "`{root}` is being structurally changed while it is iterated; change the loop variable instead"
                        ),
                        span,
                    );
                }
            }
        }
        if is_mut && !self.is_mutable_place(receiver) && !self.is_temporary(receiver) {
            self.error(
                "M020",
                format!(
                    "`{}` is called on an immutable place; declare it with `var`",
                    name
                ),
                span,
            );
        }
        if is_mut && matches!(receiver_ty, Ty::Capability(_)) {
            self.error("M020", "a capability handle cannot be mutated", span);
        }
        if consumes_args {
            for arg in args {
                self.consume(&arg.value);
            }
        }
        Some(result)
    }

    fn is_temporary(&self, expr: &Expr) -> bool {
        !matches!(
            expr.kind,
            ExprKind::Path(_) | ExprKind::Field { .. } | ExprKind::Index { .. }
        )
    }

    fn no_args(&mut self, args: &[Arg], name: &str, span: Span) {
        if !args.is_empty() {
            self.error("T031", format!("`{name}` takes no arguments"), span);
        }
    }

    fn one_arg(&mut self, args: &[Arg], expected: &Ty, name: &str, span: Span) {
        if args.len() != 1 {
            self.error(
                "T031",
                format!("`{name}` takes one argument, found {}", args.len()),
                span,
            );
        }
        if let Some(arg) = args.first() {
            let ty = self.check_expr(&arg.value, Some(expected));
            self.expect(&ty, expected, arg.value.span);
        }
    }

    fn two_args(&mut self, args: &[Arg], first: &Ty, second: &Ty, name: &str, span: Span) {
        if args.len() != 2 {
            self.error(
                "T031",
                format!("`{name}` takes two arguments, found {}", args.len()),
                span,
            );
        }
        if let Some(arg) = args.first() {
            let ty = self.check_expr(&arg.value, Some(first));
            self.expect(&ty, first, arg.value.span);
        }
        if let Some(arg) = args.get(1) {
            let ty = self.check_expr(&arg.value, Some(second));
            self.expect(&ty, second, arg.value.span);
        }
    }

    /// An object literal is a structural record. When the expected type is a
    /// declared record, the literal is checked against its fields and takes the
    /// declared type, which is the one conversion the proposal allows.
    fn check_object_literal(
        &mut self,
        fields: &[(String, Expr)],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        if let Some(Ty::Named(name)) = expected {
            if self.structs.contains_key(name) {
                let path = vec![name.clone()];
                return self.check_struct_literal(&path, fields, span);
            }
        }
        if matches!(expected, Some(Ty::Json)) {
            for (_, value) in fields {
                self.check_json_literal(value);
            }
            return Ty::Json;
        }
        let expected_fields = match expected {
            Some(Ty::Record(expected_fields)) => Some(expected_fields.clone()),
            _ => None,
        };
        if fields.is_empty() && expected_fields.is_none() {
            self.error(
                "T033",
                "cannot infer the type of `{}`; add a type annotation, write `map {}`, or write a field",
                span,
            );
            return Ty::Record(Vec::new());
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (name, value) in fields {
            if !seen.insert(name.clone()) {
                self.error(
                    "T031",
                    format!("field `{name}` is supplied twice"),
                    value.span,
                );
            }
            let field_expected = expected_fields
                .as_ref()
                .and_then(|fields| fields.iter().find(|(field, _)| field == name))
                .map(|(_, ty)| ty.clone());
            let ty = self.check_expr(value, field_expected.as_ref());
            if let Some(field_expected) = &field_expected {
                self.expect(&ty, field_expected, value.span);
            }
            out.push((name.clone(), ty));
        }
        if let Some(expected_fields) = expected_fields {
            let missing: Vec<_> = expected_fields
                .iter()
                .filter(|(name, _)| !seen.contains(name))
                .map(|(name, _)| name.clone())
                .collect();
            if !missing.is_empty() {
                self.error(
                    "T031",
                    format!("missing field(s): {}", missing.join(", ")),
                    span,
                );
            }
            for (name, _) in &out {
                if !expected_fields.iter().any(|(field, _)| field == name) {
                    self.error(
                        "T021",
                        format!("this record type has no field `{name}`"),
                        span,
                    );
                }
            }
            return Ty::Record(expected_fields);
        }
        Ty::Record(out)
    }

    /// A literal may be typed as `Json`; a variable may not convert implicitly.
    fn check_json_literal(&mut self, value: &Expr) {
        let ty = self.check_expr(value, Some(&Ty::Json));
        if matches!(ty, Ty::Json | Ty::Int | Ty::Float | Ty::Bool | Ty::Text) {
            return;
        }
        self.error(
            "T030",
            format!("`{ty}` does not convert to `Json` implicitly; encode it with `Json.encode`"),
            value.span,
        );
    }

    fn check_map_literal(
        &mut self,
        entries: &[(Expr, Expr)],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        let (key_expected, value_expected) = match expected {
            Some(Ty::Map(key, value)) => (Some((**key).clone()), Some((**value).clone())),
            _ => (None, None),
        };
        if entries.is_empty() {
            if let (Some(key), Some(value)) = (&key_expected, &value_expected) {
                return Ty::Map(Box::new(key.clone()), Box::new(value.clone()));
            }
            self.error(
                "T033",
                "cannot infer the types of `map {}`; add a type annotation",
                span,
            );
            return Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown));
        }
        let mut key_ty = key_expected.unwrap_or(Ty::Unknown);
        let mut value_ty = value_expected.unwrap_or(Ty::Unknown);
        let mut seen_keys = HashSet::new();
        for (key, value) in entries {
            // `map { "a": 1, "a": 2 }` would create two entries with one key,
            // so it is rejected like a duplicate JSON key.
            let key_label = match &key.kind {
                ExprKind::Int(value) => Some(value.to_string()),
                _ => literal_text(key),
            };
            if let Some(label) = key_label {
                if !seen_keys.insert(label.clone()) {
                    self.error(
                        "T030",
                        format!("duplicate map key `{label}`; a map has one value per key"),
                        key.span,
                    );
                }
            }
            let this_key = self.check_expr(key, None);
            if !matches!(this_key, Ty::Text | Ty::Int) {
                self.error(
                    "T030",
                    format!("a map key must be Text or Int, found `{this_key}`"),
                    key.span,
                );
            } else if key_ty == Ty::Unknown {
                key_ty = this_key;
            } else {
                self.expect(&this_key, &key_ty, key.span);
            }
            let this_value = self.check_expr(
                value,
                if value_ty == Ty::Unknown {
                    None
                } else {
                    Some(&value_ty)
                },
            );
            if value_ty == Ty::Unknown {
                value_ty = this_value;
            } else {
                self.expect(&this_value, &value_ty, value.span);
            }
        }
        Ty::Map(Box::new(key_ty), Box::new(value_ty))
    }

    fn check_generic_call(
        &mut self,
        path: &[String],
        type_args: &[TypeExpr],
        args: &[Arg],
        span: Span,
    ) -> Ty {
        if path.len() == 2 && path[0] == "Json" && path[1] == "decode" {
            if type_args.len() != 1 {
                self.error(
                    "T008",
                    "`Json.decode` needs exactly one type argument, such as `Json.decode<User>(text)`",
                    span,
                );
                return Ty::Unknown;
            }
            if args.len() != 1 {
                self.error(
                    "T031",
                    format!("`Json.decode` takes one argument, found {}", args.len()),
                    span,
                );
            }
            if let Some(arg) = args.first() {
                let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                self.expect(&ty, &Ty::Text, arg.value.span);
            }
            let target = self.resolve_type(&type_args[0]);
            let mut errors = BTreeSet::new();
            errors.insert("JsonError".into());
            return Ty::result(target, errors);
        }
        self.error(
            "T011",
            format!("`{}` does not take type arguments", path.join(".")),
            span,
        );
        Ty::Unknown
    }

    fn check_struct_literal(
        &mut self,
        path: &[String],
        fields: &[(String, Expr)],
        span: Span,
    ) -> Ty {
        let (type_name, type_fields) = if path.len() == 1 {
            let name = &path[0];
            let Some(info) = self.structs.get(name).cloned() else {
                self.error(
                    "T010",
                    format!("unknown type `{name}` in a struct literal"),
                    span,
                );
                return Ty::Unknown;
            };
            if info.alias {
                self.error("T010", format!("`{name}` is an alias, not a struct"), span);
                return Ty::Unknown;
            }
            (name.clone(), info.fields)
        } else {
            let variant = path.last().cloned().unwrap_or_default();
            let type_name = path[..path.len() - 1].join(".");
            let Some(info) = self.enum_variant(&type_name, &variant, span) else {
                return Ty::Unknown;
            };
            (type_name, info.fields)
        };
        let mut seen = HashSet::new();
        for (name, value) in fields {
            if !seen.insert(name.clone()) {
                self.error(
                    "T031",
                    format!("field `{name}` is supplied twice"),
                    value.span,
                );
            }
            if let Some(field) = type_fields.iter().find(|f| f.name == *name) {
                let ty = self.check_expr(value, Some(&field.ty));
                self.expect(&ty, &field.ty, value.span);
                self.consume(value);
            } else {
                self.error(
                    "T021",
                    format!("`{type_name}` has no field `{name}`"),
                    value.span,
                );
            }
        }
        let missing: Vec<_> = type_fields
            .iter()
            .filter(|field| !field.has_default && !seen.contains(&field.name))
            .map(|field| field.name.clone())
            .collect();
        if !missing.is_empty() {
            self.error(
                "T031",
                format!("missing field(s) in `{type_name}`: {}", missing.join(", ")),
                span,
            );
        }
        Ty::Named(type_name)
    }

    // ------------------------------------------------------------------
    // Exhaustiveness
    // ------------------------------------------------------------------

    fn check_match_exhaustive(&mut self, scrutinee: &Ty, arms: &[MatchArm], span: Span) {
        let covered = |pattern: &Pattern| -> Option<String> {
            match &pattern.kind {
                PatternKind::Enum { variant, path, .. } => {
                    if let Some(path) = path {
                        if variant.is_empty() {
                            path.last().cloned()
                        } else {
                            Some(variant.clone())
                        }
                    } else {
                        Some(variant.clone())
                    }
                }
                _ => None,
            }
        };
        let irrefutable = |pattern: &Pattern| -> bool {
            matches!(
                pattern.kind,
                PatternKind::Wildcard | PatternKind::Binding { .. }
            )
        };
        let mut seen = HashSet::new();
        let mut has_wildcard = false;
        for arm in arms {
            if arm.guard.is_some() {
                continue;
            }
            if irrefutable(&arm.pattern) {
                has_wildcard = true;
            } else if let Some(variant) = covered(&arm.pattern) {
                seen.insert(variant);
            }
        }
        if has_wildcard {
            return;
        }
        let expected: Vec<String> = match scrutinee {
            Ty::Bool => vec!["true".into(), "false".into()],
            Ty::Option(_) => vec!["Some".into(), "None".into()],
            Ty::Result(_, _) => vec!["Ok".into(), "Err".into()],
            Ty::Named(name) => self
                .enums
                .get(name)
                .map(|info| info.variants.iter().map(|v| v.name.clone()).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if expected.is_empty() {
            self.error(
                "T040",
                "this `match` is not exhaustive; add a `_` arm",
                span,
            );
            return;
        }
        let missing: Vec<String> = expected
            .into_iter()
            .filter(|name| !seen.contains(name))
            .collect();
        if !missing.is_empty() {
            let list = missing
                .iter()
                .map(|name| format!(".{name}"))
                .collect::<Vec<_>>()
                .join(", ");
            self.error(
                "T040",
                format!("this `match` is not exhaustive; missing {list}"),
                span,
            );
        }
    }
}

/// Error types that the language predeclares. They have no declaration in
/// source, so `throws` and `Result` must accept them by name.
fn is_builtin_error(name: &str) -> bool {
    matches!(name, "JsonError" | "IOError" | "ParseError" | "Timeout")
}

/// The text of a string literal with no interpolation, used for a record key.
fn literal_text(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Text(parts) if parts.len() == 1 => match &parts[0] {
            TextPart::Literal(text) => Some(text.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The root binding of a place expression, used for simple alias checks.
fn place_root(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Path(segments) if segments.len() == 1 => Some(&segments[0]),
        ExprKind::Field { base, .. } => place_root(base),
        ExprKind::Index { base, .. } => place_root(base),
        _ => None,
    }
}

fn json_encodable(ty: &Ty) -> bool {
    match ty {
        Ty::Unit
        | Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Char
        | Ty::Text
        | Ty::Json
        | Ty::Named(_)
        | Ty::Record(_)
        | Ty::Tuple(_)
        | Ty::Array(_, _)
        | Ty::List(_)
        | Ty::Map(_, _)
        | Ty::Option(_)
        | Ty::Result(_, _) => true,
        _ => false,
    }
}

fn dynamic_target_supported(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::Text | Ty::Json | Ty::Named(_) | Ty::Record(_) => true,
        Ty::Option(inner) | Ty::List(inner) => dynamic_target_supported(inner),
        Ty::Map(key, value) => **key == Ty::Text && dynamic_target_supported(value),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_syntax::parse_program;

    fn check_source(source: &str) -> CheckResult {
        let parsed = parse_program(source);
        assert!(
            !parsed.diagnostics.iter().any(|d| d.is_error()),
            "parse errors: {:?}",
            parsed.diagnostics
        );
        check(&parsed.program)
    }

    fn has_error(result: &CheckResult, code: &str) -> bool {
        result
            .diagnostics
            .iter()
            .any(|d| d.is_error() && d.code == code)
    }

    #[test]
    fn accepts_hello_world() {
        let result = check_source("fn main() {\n    print(\"Hello, world!\")\n}\n");
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn rejects_unknown_name() {
        let result = check_source("fn main() {\n    print(missing)\n}\n");
        assert!(has_error(&result, "T011"));
    }

    #[test]
    fn rejects_type_mismatch() {
        let result = check_source("fn main() {\n    let x: Int = \"text\"\n}\n");
        assert!(has_error(&result, "T030"));
    }

    #[test]
    fn cow_values_can_be_used_after_assignment() {
        let source = r#"
type Pair = { left: Text, right: Int }
fn main() {
    let a = "one"
    let b = a
    let pair = Pair { left: a, right: 2 }
    print(a)
    print(b)
    print(pair.left)
}
"#;
        let result = check_source(source);
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn rejects_a_forged_capability() {
        let result = check_source(
            "fn forge() -> Fs {\n    var fake: Fs\n    return fake\n}\nfn main() {}\n",
        );
        assert!(has_error(&result, "T033"));
    }

    #[test]
    fn rejects_aliasing_a_write_view() {
        let source = r#"
type P = { x: Int }
fn touch(a: mut P, b: &P) {}
fn main() {
    var p = P { x: 1 }
    touch(p, p)
}
"#;
        let result = check_source(source);
        assert!(has_error(&result, "M030"));
    }

    #[test]
    fn rejects_aliasing_a_method_receiver() {
        let source = r#"
type P = { x: Int }
extend P {
    fn touch(self: mut P, other: &P) {}
}
fn main() {
    var p = P { x: 1 }
    p.touch(p)
}
"#;
        let result = check_source(source);
        assert!(has_error(&result, "M030"), "{:?}", result.diagnostics);
    }

    #[test]
    fn enforces_purity() {
        let bad = check_source("fn bad() pure {\n    print(\"no\")\n}\nfn main() {}\n");
        assert!(has_error(&bad, "E010"));
        let good = check_source("fn total(a: Int) -> Int pure { return a + 1 }\nfn main() {}\n");
        assert!(
            !good.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            good.diagnostics
        );
    }

    #[test]
    fn copy_values_can_be_used_twice() {
        let result =
            check_source("fn main() {\n    let a = 1\n    let b = a\n    print(a + b)\n}\n");
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn rejects_rebinding_a_let() {
        let result = check_source("fn main() {\n    let x = 1\n    x = 2\n}\n");
        assert!(has_error(&result, "M020"));
    }

    #[test]
    fn checks_enum_exhaustiveness() {
        let source = r#"
enum Color { Red, Green }
fn main() {
    let c = Color.Red
    match c {
        .Red => print("red")
    }
}
"#;
        let result = check_source(source);
        assert!(has_error(&result, "T040"), "{:?}", result.diagnostics);
    }

    #[test]
    fn checks_error_sets() {
        let source = r#"
enum MyError { Bad }
fn fail() throws MyError {
    throw MyError.Bad
}
fn main() throws MyError {
    fail()?
}
"#;
        let result = check_source(source);
        // The unused Result is a warning, not an error; the throw is declared.
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn rejects_undeclared_error() {
        let source = r#"
enum MyError { Bad }
fn fail() {
    throw MyError.Bad
}
fn main() {}
"#;
        let result = check_source(source);
        assert!(has_error(&result, "E021"), "{:?}", result.diagnostics);
    }

    #[test]
    fn rejects_writing_through_read_parameter() {
        let source = r#"
type Point = { x: Int }
fn bump(p: &Point) {
    p.x = 2
}
fn main() {}
"#;
        let result = check_source(source);
        assert!(has_error(&result, "M020"), "{:?}", result.diagnostics);
    }

    #[test]
    fn capability_is_required_for_file_access() {
        let source = r#"
fn main() {
    let text = Text.read("x")?
}
"#;
        let result = check_source(source);
        // `Text.read` does not exist: capability access is spelled `fs.readText`.
        assert!(
            has_error(&result, "T011") || has_error(&result, "T032"),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn a_throwing_call_needs_its_error_in_the_caller() {
        let source = r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
fn main() { fail() }
"#;
        let result = check_source(source);
        assert!(has_error(&result, "E022"), "{:?}", result.diagnostics);
    }

    #[test]
    fn a_throwing_call_is_caught_by_catch_without_an_error_set() {
        let source = r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
fn main() { fail() catch (e) { print(e) } }
"#;
        let result = check_source(source);
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn a_function_value_keeps_its_error_set() {
        let source = r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
fn main() {
    let f: fn() -> Unit throws AppError = fail
    f() catch {}
}
"#;
        let result = check_source(source);
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn a_narrower_throwing_function_fits_a_wider_function_type() {
        let source = r#"
enum AppError { Bad }
enum OtherError { Worse }
fn fail() throws AppError { throw AppError.Bad }
fn takes(f: fn() -> Unit throws AppError, OtherError) {
    f() catch {}
}
fn main() {
    takes(fail)
}
"#;
        let result = check_source(source);
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn try_needs_a_fallible_expression_and_a_catch_covers_its_inside() {
        let plain = check_source("fn main() {\n    let x = 1?\n}\n");
        assert!(has_error(&plain, "T030"), "{:?}", plain.diagnostics);

        let covered = check_source(
            "enum AppError { Bad }\nfn parse() -> Result<Int, AppError> { return .Err(AppError.Bad) }\nfn main() {\n    let x = (parse()?) catch (e) { 0 }\n    print(x)\n}\n",
        );
        assert!(
            !covered.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            covered.diagnostics
        );
    }

    #[test]
    fn unsupported_items_and_bad_variadic_markers_are_errors() {
        for source in [
            "trait T { }\nfn main() { }\n",
            "extern \"C\" { }\nfn main() { }\n",
            "static V: Int = 1\nfn main() { }\n",
            "fn f(.x: Int) { }\nfn main() { }\n",
        ] {
            let parsed = morrow_syntax::parse_program(source);
            assert!(
                parsed.diagnostics.iter().any(|d| d.is_error()),
                "{source}\n{:?}",
                parsed.diagnostics
            );
        }
    }

    #[test]
    fn a_positional_argument_cannot_follow_a_named_one() {
        let result = check_source(
            "fn add(a: Int, b: Int) -> Int = a + b\nfn main() {\n    print(add(a: 1, 2))\n}\n",
        );
        assert!(has_error(&result, "T031"), "{:?}", result.diagnostics);
    }

    #[test]
    fn a_map_literal_rejects_duplicate_keys() {
        let result =
            check_source("fn main() {\n    let scores = map { \"Ada\": 1, \"Ada\": 2 }\n}\n");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.message.contains("duplicate map key")),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn mutable_iteration_rejects_a_map_and_an_immutable_place() {
        let map = check_source(
            "fn main() {\n    var scores = map { \"a\": 1 }\n    for mut entry in scores { entry = (\"a\", 2) }\n}\n",
        );
        assert!(has_error(&map, "T034"), "{:?}", map.diagnostics);

        let frozen = check_source(
            "fn main() {\n    let items = [1]\n    for mut item in items { item += 1 }\n}\n",
        );
        assert!(has_error(&frozen, "M020"), "{:?}", frozen.diagnostics);
    }

    #[test]
    fn mutable_iteration_rejects_a_structural_change() {
        let source =
            "fn main() {\n    var items = [1]\n    for mut item in items { items.push(item) }\n}\n";
        let result = check_source(source);
        assert!(has_error(&result, "M030"), "{:?}", result.diagnostics);
    }

    #[test]
    fn numeric_literals_do_not_adapt_to_float() {
        for source in [
            "fn main() {\n    let n: Float = 1\n    print(n)\n}\n",
            "fn main() {\n    print(1.0 + 1)\n}\n",
            "fn main() {\n    print(1.0 == 1)\n}\n",
        ] {
            let result = check_source(source);
            assert!(has_error(&result, "T030"), "{:?}", result.diagnostics);
        }
    }

    #[test]
    fn concise_array_and_map_types_resolve_to_existing_types() {
        let source = r#"
type Index = {Text: Int[]}
type Counter = { value: Int }
fn mapSize(index: Map<Text, List<Int>>) -> Int = index.len()

fn main() {
    let dynamic: Int[] = [1, 2]
    let generic: List<Int> = dynamic
    let fixed: Int[2] = [3, 4]
    let nested: Int[][2] = [[1], [2, 3]]
    let mixed: Int[2][] = [[1, 2], [3, 4]]
    let maybeArray: Int[]? = .Some([5])
    let maybeCells: Int?[] = [.Some(6), .None]
    var index: Index = Map.new()
    index.insert("a", [1, 2])
    let concise: {Text: Int[]} = index
    let counter: Counter = { value: 7 }
    print(dynamic.len() + generic.len() + fixed.len() + nested.len() + mixed.len())
    print(maybeArray.unwrapOr([0]).len() + maybeCells.len())
    print(mapSize(concise) + counter.value)
}
"#;
        let result = check_source(source);
        assert!(
            !result.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            result.diagnostics
        );

        let wrong = check_source("fn main() {\n    let row: Int[2] = [1, 2, 3]\n}\n");
        assert!(has_error(&wrong, "T030"), "{:?}", wrong.diagnostics);
    }
}
