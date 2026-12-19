//! Semantic checking: symbols, types, moves, error sets and capabilities.

use std::collections::{BTreeSet, HashMap, HashSet};

use morrow_diagnostics::{Diagnostic, Span};
use morrow_syntax::*;

use crate::module::ModuleApi;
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
    /// True when the type has an explicit or automatic constructor call.
    pub has_constructors: bool,
    /// Parameter lists of explicit `constructor(...)` declarations.
    pub constructor_params: Vec<Vec<ParamInfo>>,
    /// Parameters of the automatic constructor `class Name(...)`.
    pub auto_params: Vec<ParamInfo>,
    /// Requested representation (`@struct`, `@cstruct`, `extern c type`).
    pub repr: StructRepr,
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
    /// A trailing `...args: T` parameter accepts any number of extra
    /// arguments. Used by imported C functions such as `TextFormat`.
    pub variadic: bool,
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
    /// Fully resolved imports, exposed so the LSP reuses the checker's decisions.
    pub resolved_imports: ResolvedImports,
}

/// Project/context configuration for one checked source file.
#[derive(Clone, Debug)]
pub struct CheckConfig {
    pub oop_mode: OopMode,
    /// Source path relative to the project root (`src/main.morrow`).
    pub current_file: Option<String>,
    /// Explicit logical package of the current file, if it declares one.
    pub current_package: Option<String>,
}

impl Default for CheckConfig {
    fn default() -> Self {
        CheckConfig {
            oop_mode: OopMode::default(),
            current_file: None,
            current_package: None,
        }
    }
}

/// Imports resolved by the checker. LSP features and the CLI read this instead
/// of reimplementing import rules.
#[derive(Clone, Debug, Default)]
pub struct ResolvedImports {
    /// Namespace aliases to module indices (`import pkg as alias`, `use lib as x`).
    pub aliases: HashMap<String, Vec<usize>>,
    /// Modules whose visible declarations are available without a prefix.
    pub unqualified: Vec<UnqualifiedImport>,
    /// Every module imported by this file.
    pub imported_modules: Vec<usize>,
    /// Explicit logical package of this file, if any.
    pub local_package: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnqualifiedImport {
    pub module: usize,
    /// `None` means all visible declarations; `Some(name)` selects one member.
    pub selected: Option<String>,
}

pub fn check(program: &Program) -> CheckResult {
    check_with_modules(program, &[])
}

/// Check a library module. It has no `main`, but every declaration and body is
/// checked exactly like an executable. Used for `.mpk` library packages.
pub fn check_library(program: &Program) -> CheckResult {
    check_library_with_modules(program, &[])
}

/// Check a program with imported library modules available to `use`.
pub fn check_with_modules(program: &Program, modules: &[ModuleApi]) -> CheckResult {
    check_with_modules_options(program, modules, true, CheckConfig::default())
}

/// Check a library module with imported library modules available to `use`.
pub fn check_library_with_modules(program: &Program, modules: &[ModuleApi]) -> CheckResult {
    check_with_modules_options(program, modules, false, CheckConfig::default())
}

/// Check with project OOP mode and logical package context.
pub fn check_with_config(
    program: &Program,
    modules: &[ModuleApi],
    config: CheckConfig,
) -> CheckResult {
    check_with_modules_options(program, modules, true, config)
}

/// Check a library with project OOP mode and logical package context.
pub fn check_library_with_config(
    program: &Program,
    modules: &[ModuleApi],
    config: CheckConfig,
) -> CheckResult {
    check_with_modules_options(program, modules, false, config)
}

fn check_with_modules_options(
    program: &Program,
    modules: &[ModuleApi],
    require_main: bool,
    config: CheckConfig,
) -> CheckResult {
    let mut checker = Checker::with_modules_config(program, modules, config);
    checker.run_with_options(require_main);
    CheckResult {
        diagnostics: checker.diagnostics,
        types: checker.expr_types,
        conversions: checker.conversions,
        resolved_imports: checker.resolved_imports,
    }
}

struct Checker<'a> {
    program: &'a Program,
    structs: HashMap<String, StructInfo>,
    enums: HashMap<String, EnumInfo>,
    /// Struct and enum shapes reached through a module-qualified type path.
    /// They support field and pattern checks without exposing the bare name.
    module_structs: HashMap<String, StructInfo>,
    module_enums: HashMap<String, EnumInfo>,
    aliases: HashMap<String, Ty>,
    /// Alias declarations that are resolved on demand so chains work in any
    /// declaration order and cycles can be reported.
    alias_decls: HashMap<String, TypeExpr>,
    alias_spans: HashMap<String, Span>,
    /// Declaration order, so alias cycle diagnostics are deterministic.
    alias_order: Vec<String>,
    alias_stack: Vec<String>,
    alias_reported: HashSet<String>,
    constructor_sigs: HashMap<String, Vec<FnSig>>,
    auto_constructor_sigs: HashMap<String, FnSig>,
    fns: HashMap<String, FnSig>,
    methods: HashMap<(String, String), FnSig>,
    consts: HashMap<String, Ty>,
    globals: HashMap<String, VarInfo>,
    fn_decls: HashMap<String, &'a FnDecl>,
    method_decls: HashMap<(String, String), &'a FnDecl>,
    modules: Vec<ModuleApi>,
    config: CheckConfig,
    /// `use NAME as ALIAS` and the implicit prefix from `use NAME`.
    import_aliases: HashMap<String, usize>,
    unqualified_modules: Vec<usize>,
    local_names: HashSet<String>,
    local_methods: HashSet<(String, String)>,
    imported_types: HashMap<String, usize>,
    imported_values: HashMap<String, usize>,
    visible_modules: HashSet<usize>,
    project_ambiguous_types: HashMap<String, Vec<String>>,
    project_ambiguous_values: HashMap<String, Vec<String>>,
    resolved_imports: ResolvedImports,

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
    /// Scope depth at the entry of each enclosing closure. Bindings declared
    /// below that depth belong to the closure; outer bindings are captured by
    /// value and are read-only inside it.
    closure_boundaries: Vec<usize>,
    /// Effective leniency for the scope being checked.
    leniency: LeniencyConfig,
}

impl<'a> Checker<'a> {
    fn with_modules(program: &'a Program, modules: &[ModuleApi]) -> Self {
        Self::with_modules_config(program, modules, CheckConfig::default())
    }

    fn with_modules_config(
        program: &'a Program,
        modules: &[ModuleApi],
        config: CheckConfig,
    ) -> Self {
        Checker {
            program,
            structs: HashMap::new(),
            enums: HashMap::new(),
            module_structs: HashMap::new(),
            module_enums: HashMap::new(),
            aliases: HashMap::new(),
            alias_decls: HashMap::new(),
            alias_spans: HashMap::new(),
            alias_order: Vec::new(),
            alias_stack: Vec::new(),
            alias_reported: HashSet::new(),
            constructor_sigs: HashMap::new(),
            auto_constructor_sigs: HashMap::new(),
            fns: HashMap::new(),
            methods: HashMap::new(),
            consts: HashMap::new(),
            globals: HashMap::new(),
            fn_decls: HashMap::new(),
            method_decls: HashMap::new(),
            modules: modules.to_vec(),
            config,
            import_aliases: HashMap::new(),
            unqualified_modules: Vec::new(),
            local_names: HashSet::new(),
            local_methods: HashSet::new(),
            imported_types: HashMap::new(),
            imported_values: HashMap::new(),
            visible_modules: HashSet::new(),
            project_ambiguous_types: HashMap::new(),
            project_ambiguous_values: HashMap::new(),
            resolved_imports: ResolvedImports::default(),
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
            closure_boundaries: Vec::new(),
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
        self.register_imports();
        self.register_project_discovery();
        self.resolve_aliases();
        self.resolve_structs();
        self.validate_struct_reprs();
        self.resolve_enums();
        self.register_signatures();
        self.check_consts();
        self.check_struct_defaults();
        self.check_bodies();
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
            if *actual == Ty::Number && matches!(expected, Ty::Int | Ty::Float) {
                return true;
            }
            if let Ty::Option(inner) = actual {
                if **inner == *expected {
                    return true;
                }
            }
            if matches!(expected, Ty::Option(inner) if **inner == *actual) {
                return true;
            }
            if self.leniency.extended_casts_enabled() {
                if *actual == Ty::Char && *expected == Ty::Text {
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

    fn declare_global(&mut self, name: &str, ty: Ty, mutable: bool) {
        if name == "_" {
            return;
        }
        self.globals.insert(
            name.to_string(),
            VarInfo {
                ty,
                mutable,
                moved: false,
            },
        );
    }

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .or_else(|| self.globals.get(name))
    }

    fn lookup_mut(&mut self, name: &str) -> Option<&mut VarInfo> {
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.get_mut(name))
            .or_else(|| self.globals.get_mut(name))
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
        // First collect every alias declaration so chains resolve in any
        // declaration order. Imported aliases are already resolved in modules.
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if decl.generics.len() > 0 {
                if matches!(decl.kind, StructKind::Alias(_)) {
                    self.error(
                        "T090",
                        format!(
                            "generic type `{}` is parsed but monomorphisation is not implemented yet",
                            decl.name
                        ),
                        decl.name_span,
                    );
                }
                continue;
            }
            if let StructKind::Alias(inner) = &decl.kind {
                if self
                    .alias_decls
                    .insert(decl.name.clone(), inner.clone())
                    .is_none()
                {
                    self.alias_order.push(decl.name.clone());
                }
                self.alias_spans.insert(decl.name.clone(), decl.name_span);
                if let Some(info) = self.structs.get_mut(&decl.name) {
                    info.alias = true;
                }
            }
        }
        let names: Vec<String> = self.alias_order.clone();
        for name in names {
            let span = self
                .alias_spans
                .get(&name)
                .copied()
                .unwrap_or(self.program.span);
            self.resolve_alias_decl(&name, span);
        }
    }

    /// Resolve one alias declaration, following alias chains and reporting a
    /// cycle with `T015`. The resulting type is stored in `aliases`.
    fn resolve_alias_decl(&mut self, name: &str, span: Span) -> Ty {
        if let Some(ty) = self.aliases.get(name).cloned() {
            return ty;
        }
        let Some(inner) = self.alias_decls.get(name).cloned() else {
            return Ty::Unknown;
        };
        if let Some(position) = self.alias_stack.iter().position(|entry| entry == name) {
            let mut chain = self.alias_stack[position..].to_vec();
            chain.push(name.to_string());
            if self.alias_reported.insert(name.to_string()) {
                self.error(
                    "T015",
                    format!("circular type alias: {}", chain.join(" -> ")),
                    span,
                );
            }
            return Ty::Unknown;
        }
        self.alias_stack.push(name.to_string());
        let ty = self.resolve_type(&inner);
        self.alias_stack.pop();
        self.aliases.insert(name.to_string(), ty.clone());
        ty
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
                info.has_constructors =
                    !decl.constructors.is_empty() || !decl.auto_params.is_empty();
                info.repr = decl.repr.clone();
            }
        }
    }

    /// Check that `@cstruct` fields use only C-compatible value types.
    fn validate_struct_reprs(&mut self) {
        let program: &'a Program = self.program;
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if !matches!(decl.repr, StructRepr::CStruct(_)) {
                continue;
            }
            let Some(info) = self.structs.get(&decl.name).cloned() else {
                continue;
            };
            for (index, field) in decl.fields.iter().enumerate() {
                let Some(field_info) = info.fields.get(index) else {
                    continue;
                };
                let ok = match &field_info.ty {
                    Ty::Int | Ty::Float | Ty::Bool | Ty::Char => true,
                    Ty::Named(name) => self.structs.get(name).is_some_and(|inner| {
                        !inner.alias && matches!(inner.repr, StructRepr::CStruct(_))
                    }),
                    _ => false,
                };
                if !ok {
                    self.error(
                        "T016",
                        format!(
                            "field `{}` of C-compatible type `{}` has type `{}`; @cstruct fields must be Int, Float, Bool, Char or another @cstruct type",
                            field.name, decl.name, field_info.ty
                        ),
                        field.ty.span,
                    );
                }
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
                ItemKind::Struct(decl) => {
                    if !matches!(decl.kind, StructKind::Product) {
                        continue;
                    }
                    let target = decl.name.clone();
                    let receiver = Ty::Named(target.clone());
                    let mut ctors = Vec::new();
                    for ctor in &decl.constructors {
                        let sig = self.signature(ctor, Some(&receiver));
                        let ctor_sig = FnSig {
                            name: target.clone(),
                            params: sig.params,
                            ret: receiver.clone(),
                            errors: sig.errors,
                            pure: sig.pure,
                            unsafe_fn: sig.unsafe_fn,
                        };
                        ctors.push(ctor_sig);
                    }
                    let auto_params = if !decl.auto_params.is_empty() {
                        self.signature_params_only(&decl.auto_params)
                    } else {
                        Vec::new()
                    };
                    if !auto_params.is_empty() {
                        self.auto_constructor_sigs.insert(
                            target.clone(),
                            FnSig {
                                name: target.clone(),
                                params: auto_params.clone(),
                                ret: receiver.clone(),
                                errors: BTreeSet::new(),
                                pure: false,
                                unsafe_fn: false,
                            },
                        );
                    }
                    if let Some(info) = self.structs.get_mut(&target) {
                        info.constructor_params = ctors.iter().map(|c| c.params.clone()).collect();
                        info.auto_params = auto_params;
                    }
                    if !ctors.is_empty() {
                        self.constructor_sigs.insert(target.clone(), ctors);
                    }
                    for method in &decl.methods {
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

    /// Resolve a parameter list without a full function declaration. Used for
    /// the automatic constructor of `class Name(...)`.
    fn signature_params_only(&mut self, params: &[Param]) -> Vec<ParamInfo> {
        let mut resolved = Vec::new();
        let mut names = HashSet::new();
        for param in params {
            if !names.insert(param.name.clone()) {
                self.error(
                    "T005",
                    format!("parameter `{}` appears twice", param.name),
                    param.name_span,
                );
            }
            let ty = self.resolve_type(&param.ty);
            let mode = match param.mode {
                ParamMode::Value => Mode::Value,
                ParamMode::Read => Mode::Read,
                ParamMode::Write => Mode::Write,
            };
            resolved.push(ParamInfo {
                name: param.name.clone(),
                ty,
                mode,
                has_default: param.default.is_some(),
                variadic: param.variadic,
            });
        }
        resolved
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
                variadic: param.variadic,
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
            self.declare_global(&constant.name, ty, false);
            self.pop_scope();
            self.leave_attributes(saved);
        }
        for item in &program.items {
            let ItemKind::GlobalVar(variable) = &item.kind else {
                continue;
            };
            let saved = self.enter_attributes(&item.attributes);
            self.scopes.clear();
            self.push_scope();
            let annotation = variable.ty.as_ref().map(|ty| self.resolve_type(ty));
            let ty = if let Some(value) = &variable.value {
                let value_ty = self.check_expr(value, annotation.as_ref());
                let target = annotation.clone().unwrap_or(value_ty.clone());
                self.expect(&value_ty, &target, value.span);
                target
            } else if let Some(annotation) = annotation {
                if !self.has_default_value(&annotation) {
                    self.error(
                        "T033",
                        format!("`{annotation}` has no default value; add an initializer"),
                        variable.name_span,
                    );
                }
                annotation
            } else {
                self.error(
                    "T033",
                    "a top-level `var` without an initializer needs a type annotation",
                    variable.name_span,
                );
                Ty::Unknown
            };
            self.consts.insert(variable.name.clone(), ty.clone());
            self.declare_global(&variable.name, ty, true);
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

    /// Resolve every `use` / `import` item against dependency modules, logical
    /// packages and project source files.
    fn register_imports(&mut self) {
        let program: &'a Program = self.program;
        self.local_names.clear();
        self.local_methods.clear();
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
                    self.local_names.insert(function.name.clone());
                }
                ItemKind::Constant(constant) => {
                    self.local_names.insert(constant.name.clone());
                }
                ItemKind::Struct(decl) => {
                    self.local_names.insert(decl.name.clone());
                    for method in &decl.methods {
                        self.local_methods
                            .insert((decl.name.clone(), method.name.clone()));
                    }
                }
                ItemKind::Enum(decl) => {
                    self.local_names.insert(decl.name.clone());
                }
                ItemKind::Extend(decl) => {
                    if let TypeKind::Path { path, .. } = &decl.target.kind {
                        if let Some(target) = path.last() {
                            for method in &decl.methods {
                                self.local_methods
                                    .insert((target.clone(), method.name.clone()));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.apply_package_declaration();
        for item in &program.items {
            let ItemKind::Use(use_decl) = &item.kind else {
                continue;
            };
            let imports = effective_use_items(use_decl);
            if imports.is_empty() {
                self.error("T006", "empty import path", use_decl.span);
                continue;
            }
            for declaration in &imports {
                self.resolve_import_item(declaration, use_decl.span);
            }
        }
    }

    fn apply_package_declaration(&mut self) {
        if let Some(decl) = self.program.package.clone() {
            let name = decl.path.join(".");
            if !self.config.oop_mode.allows_packages() {
                self.error(
                    "T014",
                    format!(
                        "`package {name}` is not allowed when `oop_mode = \"file\"`; remove the declaration or set `[language] oop_mode = \"hybrid\"` in morrow.toml"
                    ),
                    decl.span,
                );
                self.resolved_imports.local_package = None;
                self.config.current_package = None;
            } else if name.is_empty() {
                self.error("T006", "empty `package` declaration", decl.span);
            } else {
                self.resolved_imports.local_package = Some(name.clone());
                self.config.current_package = Some(name);
            }
        } else {
            self.resolved_imports.local_package = self.config.current_package.clone();
        }
    }

    fn module_visible(&self, index: usize, name: &str) -> bool {
        self.modules[index].name_visible_to(name, self.config.current_package.as_deref())
    }

    fn module_exposes_unqualified(&self, index: usize, name: &str) -> bool {
        self.resolved_imports.unqualified.iter().any(|entry| {
            entry.module == index
                && entry
                    .selected
                    .as_deref()
                    .is_none_or(|selected| selected == name)
        })
    }

    fn report_hidden(&mut self, index: usize, name: &str, label: &str, span: Span) {
        let origin = self.modules[index].origin_label();
        self.error(
            "T012",
            format!(
                "{label} `{name}` in {origin} is not visible from this package; mark it `pub` or stay in the same package"
            ),
            span,
        );
    }

    fn report_project_ambiguity(&mut self, name: &str, origins: &[String], span: Span) {
        self.error(
            "T013",
            format!(
                "ambiguous declaration `{name}`: visible in {}; add an explicit import or use a qualified name",
                origins.join(", ")
            ),
            span,
        );
    }

    /// Find the longest module/package prefix of an import path.
    fn find_module_prefix(&self, path: &[String]) -> Option<(usize, usize)> {
        for length in (1..=path.len()).rev() {
            let prefix = path[..length].join(".");
            if let Some(index) = self
                .modules
                .iter()
                .position(|module| module.is_dependency && module.matches_name(&prefix))
            {
                return Some((index, length));
            }
            if self.config.oop_mode.allows_packages() {
                if let Some(index) = self.modules.iter().position(|module| {
                    module.is_package
                        && (module.package.as_deref() == Some(prefix.as_str())
                            || module.name == prefix
                            || module.matches_name(&prefix))
                }) {
                    return Some((index, length));
                }
            }
            if let Some(index) = self.modules.iter().position(|module| {
                !module.is_dependency
                    && !module.is_package
                    && module.file_module_path.join(".") == prefix
            }) {
                return Some((index, length));
            }
        }
        None
    }

    fn file_module_index(&self, path: &[String]) -> Option<usize> {
        let prefix = path.join(".");
        self.modules.iter().position(|module| {
            !module.is_dependency
                && !module.is_package
                && module.file_module_path.join(".") == prefix
        })
    }

    fn resolve_file_glob(&self, prefix: &[String], _span: Span) -> Option<Vec<usize>> {
        let current_dir = self
            .modules
            .iter()
            .find(|module| {
                !module.is_dependency
                    && !module.is_package
                    && module.source_relative.as_deref() == self.config.current_file.as_deref()
                    && self.config.current_file.is_some()
            })
            .map(|module| {
                let mut directory = module.file_module_path.clone();
                directory.pop();
                directory
            })
            .unwrap_or_default();
        let mut candidates: Vec<Vec<String>> = Vec::new();
        let mut relative = current_dir;
        relative.extend(prefix.iter().cloned());
        candidates.push(relative);
        candidates.push(prefix.to_vec());
        let mut seen: HashSet<Vec<String>> = HashSet::new();
        for candidate in candidates {
            if !seen.insert(candidate.clone()) {
                continue;
            }
            let mut indices: Vec<usize> = self
                .modules
                .iter()
                .enumerate()
                .filter(|(_, module)| {
                    !module.is_dependency
                        && !module.is_package
                        && module.file_module_path.len() == candidate.len() + 1
                        && module.file_module_path[..candidate.len()] == candidate[..]
                        && module.source_relative.as_deref() != self.config.current_file.as_deref()
                })
                .map(|(index, _)| index)
                .collect();
            if !indices.is_empty() {
                indices.sort_by(|left, right| {
                    self.modules[*left]
                        .file_module_path
                        .cmp(&self.modules[*right].file_module_path)
                });
                return Some(indices);
            }
        }
        None
    }

    fn record_imported_module(&mut self, index: usize) {
        self.visible_modules.insert(index);
        if !self.resolved_imports.imported_modules.contains(&index) {
            self.resolved_imports.imported_modules.push(index);
        }
    }

    fn report_alias_conflict(&mut self, alias: &str, existing: usize, incoming: usize, span: Span) {
        if existing != incoming {
            let left = self.modules[existing].origin_label();
            let right = self.modules[incoming].origin_label();
            self.error(
                "T013",
                format!("ambiguous import alias `{alias}`: refers to both {left} and {right}"),
                span,
            );
        }
    }

    fn resolve_import_item(&mut self, declaration: &UseItem, declaration_span: Span) {
        let path = &declaration.path;
        let span = if declaration.span.end > declaration.span.start {
            declaration.span
        } else {
            declaration_span
        };
        if path.is_empty() {
            self.error("T006", "empty import path", span);
            return;
        }
        if path[0] == "std" {
            return;
        }
        if path[0] == "crate" {
            self.error(
                "M010",
                "`crate` imports are not supported; use a file module path or a logical package",
                span,
            );
            return;
        }
        let dotted = path.join(".");
        if declaration.glob {
            if let Some(index) = self
                .modules
                .iter()
                .position(|module| module.is_dependency && module.matches_name(&dotted))
            {
                if path.len() == 1 {
                    if let Some(existing) = self.import_aliases.get(&path[0]).copied() {
                        self.report_alias_conflict(&path[0], existing, index, span);
                    } else {
                        self.import_aliases.insert(path[0].clone(), index);
                    }
                }
                self.expose_module(index, None, span);
                return;
            }
            if self.config.oop_mode.allows_packages() {
                if let Some(index) = self.modules.iter().position(|module| {
                    module.is_package
                        && (module.package.as_deref() == Some(dotted.as_str())
                            || module.name == dotted
                            || module.matches_name(&dotted))
                }) {
                    self.expose_module(index, None, span);
                    return;
                }
            }
            if let Some(indices) = self.resolve_file_glob(path, span) {
                for index in indices {
                    self.expose_module(index, None, span);
                }
                return;
            }
            if let Some(index) = self.file_module_index(path) {
                self.expose_module(index, None, span);
                return;
            }
            self.error(
                "T006",
                format!("import glob `{dotted}.*` matched no package or source files"),
                span,
            );
            return;
        }
        let Some((index, consumed)) = self.find_module_prefix(path) else {
            self.error(
                "T006",
                format!("unknown module or package `{dotted}`"),
                span,
            );
            return;
        };
        if consumed == path.len() {
            if let Some(alias) = &declaration.alias {
                if let Some(existing) = self.import_aliases.get(alias).copied() {
                    self.report_alias_conflict(alias, existing, index, span);
                } else {
                    self.import_aliases.insert(alias.clone(), index);
                }
                self.resolved_imports
                    .aliases
                    .entry(alias.clone())
                    .or_default()
                    .push(index);
                self.record_imported_module(index);
                self.merge_module_methods(index, None);
                return;
            }
            if path.len() == 1 {
                let key = path[0].clone();
                if let Some(existing) = self.import_aliases.get(&key).copied() {
                    self.report_alias_conflict(&key, existing, index, span);
                } else {
                    self.import_aliases.insert(key, index);
                }
            }
            self.expose_module(index, None, span);
            return;
        }
        let remainder = &path[consumed..];
        if remainder.len() != 1 {
            self.error(
                "T006",
                format!("unknown module or package `{dotted}`"),
                span,
            );
            return;
        }
        let member = &remainder[0];
        if let Some(alias) = &declaration.alias {
            self.error(
                "T006",
                format!(
                    "cannot alias declaration `{member}` from {}; alias the package or module instead",
                    self.modules[index].origin_label()
                ),
                span,
            );
            let _ = alias;
            return;
        }
        if !self.modules[index].has_any_item(member) {
            self.error(
                "T006",
                format!(
                    "{} has no declaration `{member}`",
                    self.modules[index].origin_label()
                ),
                span,
            );
            return;
        }
        if !self.module_visible(index, member) {
            self.report_hidden(index, member, "declaration", span);
            return;
        }
        self.expose_module(index, Some(member), span);
    }

    fn merge_module_methods(&mut self, index: usize, only_target: Option<&str>) {
        let module = self.modules[index].clone();
        let mut keys: Vec<(String, String)> = module.methods.keys().cloned().collect();
        keys.sort();
        for (target, method) in keys {
            if let Some(only) = only_target {
                if target != only {
                    continue;
                }
            }
            if !self.module_visible(index, &target) {
                continue;
            }
            let key = (target.clone(), method.clone());
            if !self.local_methods.contains(&key) && !self.methods.contains_key(&key) {
                if let Some(sig) = module.methods.get(&(target, method)) {
                    self.methods.insert(key, sig.clone());
                }
            }
        }
    }

    fn record_type_origin(&mut self, name: &str, index: usize, span: Span) -> bool {
        if self.local_names.contains(name) {
            return false;
        }
        if let Some(existing) = self.imported_types.get(name).copied() {
            if existing != index {
                let left = self.modules[existing].origin_label();
                let right = self.modules[index].origin_label();
                self.error(
                    "T013",
                    format!("ambiguous name `{name}`: imported from both {left} and {right}"),
                    span,
                );
            }
            return false;
        }
        if self.structs.contains_key(name)
            || self.enums.contains_key(name)
            || self.aliases.contains_key(name)
        {
            return false;
        }
        self.imported_types.insert(name.to_string(), index);
        true
    }

    fn record_value_origin(&mut self, name: &str, index: usize, span: Span) -> bool {
        if self.local_names.contains(name) {
            return false;
        }
        if let Some(existing) = self.imported_values.get(name).copied() {
            if existing != index {
                let left = self.modules[existing].origin_label();
                let right = self.modules[index].origin_label();
                self.error(
                    "T013",
                    format!("ambiguous name `{name}`: imported from both {left} and {right}"),
                    span,
                );
            }
            return false;
        }
        if self.fns.contains_key(name) || self.consts.contains_key(name) {
            return false;
        }
        self.imported_values.insert(name.to_string(), index);
        true
    }

    fn remember_module_type(&mut self, index: usize, name: &str) {
        self.remember_module_type_depth(index, name, 0);
    }

    fn remember_module_type_depth(&mut self, index: usize, name: &str, depth: usize) {
        if depth > 32 {
            return;
        }
        let Some(module) = self.modules.get(index) else {
            return;
        };
        let struct_info = module.structs.get(name).cloned();
        let enum_info = module.enums.get(name).cloned();
        let alias = module.aliases.get(name).cloned();
        if let Some(info) = struct_info {
            self.module_structs
                .entry(name.to_string())
                .or_insert_with(|| info.clone());
            for field in &info.fields {
                self.remember_types_in_module_depth(index, &field.ty, depth + 1);
            }
            return;
        }
        if let Some(info) = enum_info {
            self.module_enums
                .entry(name.to_string())
                .or_insert_with(|| info.clone());
            return;
        }
        if let Some(ty) = alias {
            self.aliases
                .entry(name.to_string())
                .or_insert_with(|| ty.clone());
            self.remember_types_in_module_depth(index, &ty, depth + 1);
        }
    }

    /// Record the struct shape behind a module alias such as
    /// `pub type Texture2D = Texture`, so field access through the alias can
    /// look up the target struct's fields.
    fn remember_alias_target(&mut self, index: usize, ty: &Ty) {
        self.remember_types_in_module(index, ty);
    }

    fn remember_types_in_module(&mut self, index: usize, ty: &Ty) {
        self.remember_types_in_module_depth(index, ty, 0);
    }

    fn remember_types_in_module_depth(&mut self, index: usize, ty: &Ty, depth: usize) {
        if depth > 32 {
            return;
        }
        match ty {
            Ty::Named(target) => {
                let target = target.clone();
                self.remember_module_type_depth(index, &target, depth + 1);
                self.merge_module_methods(index, Some(&target));
            }
            Ty::List(inner) | Ty::Option(inner) | Ty::Slice(inner) | Ty::Array(inner, _) => {
                self.remember_types_in_module_depth(index, inner, depth + 1)
            }
            Ty::Result(inner, _) => self.remember_types_in_module_depth(index, inner, depth + 1),
            Ty::Map(key, value) => {
                self.remember_types_in_module_depth(index, key, depth + 1);
                self.remember_types_in_module_depth(index, value, depth + 1);
            }
            Ty::Tuple(items) => {
                for item in items {
                    self.remember_types_in_module_depth(index, item, depth + 1);
                }
            }
            Ty::Record(fields) => {
                for (_, field) in fields {
                    self.remember_types_in_module_depth(index, field, depth + 1);
                }
            }
            Ty::Function(params, ret, _) => {
                for param in params {
                    self.remember_types_in_module_depth(index, param, depth + 1);
                }
                self.remember_types_in_module_depth(index, ret, depth + 1);
            }
            _ => {}
        }
    }

    fn insert_type_from(&mut self, index: usize, name: &str, span: Span) {
        let module = self.modules[index].clone();
        let struct_info = module.structs.get(name).cloned();
        let enum_info = module.enums.get(name).cloned();
        let alias = module.aliases.get(name).cloned();
        if struct_info.is_none() && enum_info.is_none() && alias.is_none() {
            return;
        }
        if !self.record_type_origin(name, index, span) {
            return;
        }
        if let Some(ty) = alias {
            self.remember_alias_target(index, &ty);
            self.aliases.insert(name.to_string(), ty);
        } else if let Some(info) = struct_info {
            self.structs.insert(name.to_string(), info);
        } else if let Some(info) = enum_info {
            self.enums.insert(name.to_string(), info);
        }
    }

    fn insert_value_from(&mut self, index: usize, name: &str, span: Span) {
        let module = self.modules[index].clone();
        let function = module.functions.get(name).cloned();
        let constant = module.constants.get(name).cloned();
        if function.is_none() && constant.is_none() {
            return;
        }
        if !self.record_value_origin(name, index, span) {
            return;
        }
        if let Some(sig) = function {
            let ret = sig.ret.clone();
            self.remember_types_in_module(index, &ret);
            self.fns.insert(name.to_string(), sig);
        } else if let Some(ty) = constant {
            self.consts.insert(name.to_string(), ty);
        }
    }

    /// Expose a module's declarations without a prefix. `only` selects one
    /// declaration imported explicitly.
    fn expose_module(&mut self, index: usize, only: Option<&str>, span: Span) {
        let module = self.modules[index].clone();
        if let Some(name) = only {
            if !self.module_visible(index, name) {
                self.report_hidden(index, name, "declaration", span);
                return;
            }
            self.insert_type_from(index, name, span);
            self.insert_value_from(index, name, span);
            self.merge_module_methods(index, Some(name));
            let entry = UnqualifiedImport {
                module: index,
                selected: Some(name.to_string()),
            };
            if !self.resolved_imports.unqualified.contains(&entry) {
                self.resolved_imports.unqualified.push(entry);
            }
        } else {
            let mut type_names: BTreeSet<String> = BTreeSet::new();
            type_names.extend(module.structs.keys().cloned());
            type_names.extend(module.enums.keys().cloned());
            type_names.extend(module.aliases.keys().cloned());
            for name in type_names {
                if self.module_visible(index, &name) {
                    self.insert_type_from(index, &name, span);
                }
            }
            let mut value_names: BTreeSet<String> = BTreeSet::new();
            value_names.extend(module.functions.keys().cloned());
            value_names.extend(module.constants.keys().cloned());
            for name in value_names {
                if self.module_visible(index, &name) {
                    self.insert_value_from(index, &name, span);
                }
            }
            self.merge_module_methods(index, None);
            let entry = UnqualifiedImport {
                module: index,
                selected: None,
            };
            if !self.resolved_imports.unqualified.contains(&entry) {
                self.resolved_imports.unqualified.push(entry);
            }
        }
        if !self.unqualified_modules.contains(&index) {
            self.unqualified_modules.push(index);
        }
        self.record_imported_module(index);
    }

    /// Project/Hybrid discovery of visible declarations from logical packages.
    fn register_project_discovery(&mut self) {
        if !self.config.oop_mode.discovers_project_wide() {
            return;
        }
        let mut modules: Vec<usize> = self
            .modules
            .iter()
            .enumerate()
            .filter(|(_, module)| module.is_package && !module.is_dependency)
            .map(|(index, _)| index)
            .collect();
        if modules.is_empty() {
            return;
        }
        modules.sort_by(|left, right| self.modules[*left].name.cmp(&self.modules[*right].name));
        let span = self
            .program
            .package
            .as_ref()
            .map(|package| package.span)
            .unwrap_or(self.program.span);
        let mut type_names: BTreeSet<String> = BTreeSet::new();
        for index in &modules {
            type_names.extend(self.modules[*index].structs.keys().cloned());
            type_names.extend(self.modules[*index].enums.keys().cloned());
            type_names.extend(self.modules[*index].aliases.keys().cloned());
        }
        for name in type_names {
            if self.local_names.contains(&name) || self.imported_types.contains_key(&name) {
                continue;
            }
            let candidates: Vec<usize> = modules
                .iter()
                .copied()
                .filter(|index| {
                    self.modules[*index].has_type(&name) && self.module_visible(*index, &name)
                })
                .collect();
            if candidates.is_empty() {
                continue;
            }
            let chosen = candidates[0];
            if candidates.len() > 1 {
                let origins: Vec<String> = candidates
                    .iter()
                    .map(|index| self.modules[*index].origin_label())
                    .collect();
                self.project_ambiguous_types
                    .entry(name.clone())
                    .or_insert(origins);
                continue;
            }
            if self.modules[chosen].ambiguous.contains(&name) {
                self.project_ambiguous_types
                    .entry(name.clone())
                    .or_insert_with(|| {
                        vec![format!(
                            "multiple declarations in {}",
                            self.modules[chosen].origin_label()
                        )]
                    });
                continue;
            }
            self.insert_type_from(chosen, &name, span);
            self.merge_module_methods(chosen, Some(&name));
        }
        let mut value_names: BTreeSet<String> = BTreeSet::new();
        for index in &modules {
            value_names.extend(self.modules[*index].functions.keys().cloned());
            value_names.extend(self.modules[*index].constants.keys().cloned());
        }
        for name in value_names {
            if self.local_names.contains(&name) || self.imported_values.contains_key(&name) {
                continue;
            }
            let candidates: Vec<usize> = modules
                .iter()
                .copied()
                .filter(|index| {
                    let module = &self.modules[*index];
                    (module.functions.contains_key(&name) || module.constants.contains_key(&name))
                        && self.module_visible(*index, &name)
                })
                .collect();
            if candidates.is_empty() {
                continue;
            }
            let chosen = candidates[0];
            if candidates.len() > 1 {
                let origins: Vec<String> = candidates
                    .iter()
                    .map(|index| self.modules[*index].origin_label())
                    .collect();
                self.project_ambiguous_values
                    .entry(name.clone())
                    .or_insert(origins);
                continue;
            }
            if self.modules[chosen].ambiguous.contains(&name) {
                self.project_ambiguous_values
                    .entry(name.clone())
                    .or_insert_with(|| {
                        vec![format!(
                            "multiple declarations in {}",
                            self.modules[chosen].origin_label()
                        )]
                    });
                continue;
            }
            self.insert_value_from(chosen, &name, span);
        }
    }

    /// Resolve a use-site path such as `alias.Type`, `pkg.sub.func` or
    /// `entities.player.Type` into a module index and the remaining member path.
    fn resolve_module_path(&self, segments: &[String]) -> Option<(usize, Vec<String>)> {
        if segments.is_empty() {
            return None;
        }
        if let Some(index) = self.import_aliases.get(&segments[0]).copied() {
            return Some((index, segments[1..].to_vec()));
        }
        for length in (1..=segments.len()).rev() {
            let prefix = segments[..length].join(".");
            if self.config.oop_mode.allows_packages() {
                if let Some(index) = self.modules.iter().enumerate().find_map(|(index, module)| {
                    if module.is_package
                        && !module.is_dependency
                        && (module.package.as_deref() == Some(prefix.as_str())
                            || module.name == prefix
                            || module.matches_name(&prefix))
                    {
                        Some(index)
                    } else {
                        None
                    }
                }) {
                    return Some((index, segments[length..].to_vec()));
                }
            }
            if let Some(index) = self.modules.iter().enumerate().find_map(|(index, module)| {
                if !module.is_dependency
                    && !module.is_package
                    && module.file_module_path.join(".") == prefix
                    && self.visible_modules.contains(&index)
                {
                    Some(index)
                } else {
                    None
                }
            }) {
                return Some((index, segments[length..].to_vec()));
            }
        }
        None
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
        if path.len() == 1 && self.alias_decls.contains_key(&name) {
            if !args.is_empty() {
                self.error(
                    "T008",
                    "generic type arguments on an alias are not implemented yet",
                    span,
                );
            }
            let alias_span = self.alias_spans.get(&name).copied().unwrap_or(span);
            return self.resolve_alias_decl(&name, alias_span);
        }
        if path.len() >= 2 {
            if let Some((index, rest)) = self.resolve_module_path(path) {
                if rest.len() != 1 {
                    self.error("T010", format!("unknown type `{}`", path.join(".")), span);
                    return Ty::Unknown;
                }
                let item = rest[0].clone();
                if !self.modules[index].has_type(&item) {
                    if self.modules[index].has_any_item(&item) {
                        self.report_hidden(index, &item, "type", span);
                    } else {
                        self.error(
                            "T010",
                            format!(
                                "unknown type `{item}` in {}",
                                self.modules[index].origin_label()
                            ),
                            span,
                        );
                    }
                    return Ty::Unknown;
                }
                if !self.module_visible(index, &item) {
                    self.report_hidden(index, &item, "type", span);
                    return Ty::Unknown;
                }
                if let Some(ty) = self.modules[index].aliases.get(&item).cloned() {
                    if !args.is_empty() {
                        self.error(
                            "T008",
                            "generic type arguments on an alias are not implemented yet",
                            span,
                        );
                    }
                    self.remember_alias_target(index, &ty);
                    return ty;
                }
                if !args.is_empty() {
                    self.error(
                        "T090",
                        "generic type arguments are not implemented yet",
                        span,
                    );
                }
                self.remember_module_type(index, &item);
                self.merge_module_methods(index, Some(&item));
                return Ty::Named(item);
            }
        }
        if self.generic_names.contains(&name) {
            return Ty::Unknown;
        }
        match name.as_str() {
            "Unit" => Ty::Unit,
            "Int" | "Integer" => Ty::Int,
            "Float" | "Double" => Ty::Float,
            "Number" => Ty::Number,
            "Bool" | "Boolean" => Ty::Bool,
            "Char" => Ty::Char,
            "Text" | "String" => Ty::Text,
            "Bytes" => Ty::Bytes,
            "Decimal" => {
                self.error(
                    "T017",
                    "`Decimal` is not a built-in alias; Morrow has no decimal floating-point type",
                    span,
                );
                Ty::Unknown
            }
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
                if let Some(origins) = self.project_ambiguous_types.get(&name).cloned() {
                    self.error(
                        "T013",
                        format!(
                            "ambiguous declaration `{name}`: visible in {}; add an explicit import or use a qualified name",
                            origins.join(", ")
                        ),
                        span,
                    );
                } else {
                    self.error("T010", format!("unknown type `{}`", path.join(".")), span);
                }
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
        // `Int` and `Float` are `Number` values without changing their
        // representation. This widening never depends on leniency and needs
        // no runtime conversion.
        if matches!(actual, Ty::Int | Ty::Float) && *expected == Ty::Number {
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
        // Branches that already involve `Number` keep `Number`; two concrete
        // numeric types still need a `Number` annotation or an explicit cast.
        if matches!(left, Ty::Number) && matches!(right, Ty::Int | Ty::Float | Ty::Number) {
            return Ty::Number;
        }
        if matches!(right, Ty::Number) && matches!(left, Ty::Int | Ty::Float) {
            return Ty::Number;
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
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if !matches!(decl.kind, StructKind::Product) {
                continue;
            }
            let saved = self.enter_attributes(&item.attributes);
            let receiver = Ty::Named(decl.name.clone());
            for method in &decl.methods {
                let method_saved = self.enter_attributes(&method.attributes);
                self.check_function(method, Some(&receiver));
                self.leave_attributes(method_saved);
            }
            if let Some(init) = &decl.init {
                let init_saved = self.enter_attributes(&init.attributes);
                self.scopes.clear();
                self.push_scope();
                self.return_ty = Ty::Unit;
                self.errors = BTreeSet::new();
                self.pure = false;
                self.loop_depth = 0;
                self.labels.clear();
                self.caught = 0;
                self.iter_roots.clear();
                self.declare("self", receiver.clone(), true);
                let body_ty = self.check_block(init, Some(&Ty::Unit));
                self.expect(&body_ty, &Ty::Unit, init.span);
                self.pop_scope();
                self.leave_attributes(init_saved);
            }
            for ctor in &decl.constructors {
                self.check_constructor(decl, ctor);
            }
            self.leave_attributes(saved);
        }
    }

    fn check_constructor(&mut self, decl: &StructDecl, ctor: &FnDecl) {
        let saved = self.enter_attributes(&ctor.attributes);
        self.scopes.clear();
        self.push_scope();
        self.return_ty = Ty::Unit;
        self.errors = BTreeSet::new();
        self.pure = false;
        self.loop_depth = 0;
        self.labels.clear();
        self.caught = 0;
        self.iter_roots.clear();
        for param in &ctor.params {
            let ty = self.resolve_type(&param.ty);
            self.declare(&param.name, ty, param.mode == ParamMode::Write);
        }
        self.declare("self", Ty::Named(decl.name.clone()), true);
        for param in &ctor.params {
            if let Some(default) = &param.default {
                let ty = self.resolve_type(&param.ty);
                let value_ty = self.check_expr(default, Some(&ty));
                self.expect(&value_ty, &ty, default.span);
            }
        }
        if let FnBody::Block(block) = &ctor.body {
            let body_ty = self.check_block(block, Some(&Ty::Unit));
            self.expect(&body_ty, &Ty::Unit, block.span);
            let mut assigned = HashSet::new();
            collect_self_assignments(block, &mut assigned);
            for field in &decl.fields {
                if !field.default.is_some() && !assigned.contains(&field.name) {
                    self.error(
                        "T034",
                        format!(
                            "constructor of `{}` does not initialize field `{}`",
                            decl.name, field.name
                        ),
                        ctor.name_span,
                    );
                }
            }
        } else {
            self.error(
                "T034",
                "a constructor needs a `{ ... }` body",
                ctor.name_span,
            );
        }
        self.pop_scope();
        self.leave_attributes(saved);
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
                    if let Some(boundary) = self.closure_boundaries.last().copied() {
                        let declared = self
                            .scopes
                            .iter()
                            .rposition(|scope| scope.contains_key(root));
                        if declared.is_some_and(|depth| depth < boundary) {
                            self.error(
                                "M020",
                                format!(
                                    "cannot assign to captured variable `{root}`; closure capture is read-only"
                                ),
                                place.span,
                            );
                        }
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
            ExprKind::Path(segments)
                if !segments.is_empty() && self.lookup(&segments[0]).is_some() =>
            {
                let name = &segments[0];
                let (mut ty, moved) = self
                    .lookup(name)
                    .map(|var| (var.ty.clone(), var.moved))
                    .expect("checked lookup above");
                if moved {
                    self.error(
                        "M010",
                        format!("`{name}` is used after it was moved"),
                        expr.span,
                    );
                }
                for field in &segments[1..] {
                    if matches!(ty, Ty::Json) {
                        self.error(
                            "T020",
                            "a `Json` value is read-only; convert or decode it into a typed record or `Map` before assigning through a field",
                            expr.span,
                        );
                        return Ty::Unknown;
                    }
                    ty = self.field_type(&ty, field, expr.span);
                }
                ty
            }
            ExprKind::Path(segments) if segments.len() == 1 => {
                let name = &segments[0];
                self.error(
                    "T011",
                    format!("unknown name `{name}` in this scope"),
                    expr.span,
                );
                Ty::Unknown
            }
            ExprKind::Field { base, name } => {
                if let Some((index, rest)) = self.module_qualified_path(expr) {
                    return self.check_module_value_path(index, &rest, expr.span);
                }
                let base_ty = self.check_expr(base, None);
                if matches!(base_ty, Ty::Json) {
                    self.error(
                        "T020",
                        "a `Json` value is read-only; convert or decode it into a typed record or `Map` before assigning through a field",
                        expr.span,
                    );
                    return Ty::Unknown;
                }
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
                    Ty::Json => {
                        self.error(
                            "T020",
                            "a `Json` value is read-only; convert or decode it into a typed record or `Map` before assigning through an index",
                            expr.span,
                        );
                        Ty::Unknown
                    }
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
            (Ty::Record(fields), Ty::Named(name)) => match self
                .structs
                .get(name)
                .or_else(|| self.module_structs.get(name))
            {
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
                if let Some(info) = self
                    .structs
                    .get(type_name)
                    .or_else(|| self.module_structs.get(type_name))
                {
                    if let Some(field) = info.fields.iter().find(|f| f.name == name) {
                        return field.ty.clone();
                    }
                }
                if let Some(alias) = self.aliases.get(type_name).cloned() {
                    if alias != *base_ty {
                        return self.field_type(&alias, name, span);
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
            | Ty::Number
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
                if let Some(info) = self
                    .structs
                    .get(name)
                    .or_else(|| self.module_structs.get(name))
                {
                    info.fields.iter().all(|field| self.is_copy_ty(&field.ty))
                } else if let Some(info) =
                    self.enums.get(name).or_else(|| self.module_enums.get(name))
                {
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
            Ty::Named(name) => self
                .structs
                .get(name)
                .or_else(|| self.module_structs.get(name))
                .is_some_and(|info| {
                    info.fields
                        .iter()
                        .all(|field| field.has_default || self.has_default_value(&field.ty))
                }),
            _ => false,
        }
    }

    fn is_mutable_place(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Path(segments) if !segments.is_empty() => self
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
        let number_ok = *ty == Ty::Number && matches!(literal_ty, Ty::Int | Ty::Float);
        if *ty != Ty::Unknown && literal_ty != *ty && !number_ok {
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
        let enum_info = self
            .enums
            .get(type_name)
            .or_else(|| self.module_enums.get(type_name));
        match enum_info.and_then(|info| {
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
                    .or_else(|| self.module_enums.get(type_name))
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

    fn check_variant_call(
        &mut self,
        enum_name: &str,
        variant_name: &str,
        args: &[Arg],
        span: Span,
    ) -> Ty {
        if !self.enums.contains_key(enum_name) {
            self.error("T010", format!("unknown type `{enum_name}`"), span);
            return Ty::Unknown;
        }
        let Some(variant) = self.enum_variant(enum_name, variant_name, span) else {
            return Ty::Unknown;
        };
        let field_types: Vec<Ty> = variant.fields.iter().map(|f| f.ty.clone()).collect();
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
        Ty::Named(enum_name.to_string())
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
        let normalized: Option<Vec<String>> = path.and_then(|p| {
            if p.len() >= 2 {
                if let Some((index, rest)) = self.resolve_module_path(p) {
                    let module = &self.modules[index];
                    if rest.len() == 2 && module.enums.contains_key(&rest[0]) {
                        return Some(vec![rest[0].clone(), rest[1].clone()]);
                    }
                    if rest.len() == 1
                        && !variant_name.is_empty()
                        && module.enums.contains_key(&rest[0])
                    {
                        return Some(vec![rest[0].clone()]);
                    }
                }
            }
            None
        });
        let effective_path = normalized.as_deref().or(path);
        let (type_name, variant) = if let Some(path) = effective_path {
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
                } else if path.len() == 3
                    && self
                        .import_aliases
                        .get(&path[0])
                        .is_some_and(|index| self.modules[*index].enums.contains_key(&path[1]))
                {
                    (path[1].clone(), path[2].clone())
                } else {
                    let variant = path.last().cloned().unwrap_or_default();
                    (path[..path.len() - 1].join("."), variant)
                }
            } else if path.len() == 2
                && self
                    .import_aliases
                    .get(&path[0])
                    .is_some_and(|index| self.modules[*index].enums.contains_key(&path[1]))
            {
                (path[1].clone(), variant_name.to_string())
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
        let normalized = if path.len() >= 2 {
            if let Some((index, rest)) = self.resolve_module_path(path) {
                let matched = {
                    let module = &self.modules[index];
                    (rest.len() == 1 && module.structs.contains_key(&rest[0]))
                        || (rest.len() == 2 && module.enums.contains_key(&rest[0]))
                };
                if matched {
                    self.remember_module_type(index, &rest[0]);
                    Some(rest)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let path: &[String] = normalized.as_deref().unwrap_or(path);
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
            self.structs
                .get(name)
                .or_else(|| self.module_structs.get(name))
                .cloned()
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
                    } else if element_ty == ty {
                        // Same element type.
                    } else if element_ty.is_numeric() && ty.is_numeric() {
                        // Mixed numeric elements need a common type. A `Number`
                        // annotation already covers this; without one, infer
                        // `Number` so `[1, 2.5]` keeps both representations.
                        if element_expected.is_some() {
                            self.expect(&ty, &element_ty, item.span);
                        } else {
                            element_ty = Ty::Number;
                        }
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
                if let Some((index, rest)) = self.module_qualified_path(expr) {
                    return self.check_module_value_path(index, &rest, expr.span);
                }
                let base_ty = self.check_expr(base, None);
                self.field_type(&base_ty, name, expr.span)
            }
            ExprKind::OptionalField { base, name } => {
                let base_ty = self.check_expr(base, None);
                let inner = match base_ty {
                    Ty::Option(inner) => *inner,
                    other => other,
                };
                self.field_type(&inner, name, expr.span)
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
                    Ty::Named(name)
                        if self.structs.contains_key(&name)
                            || self.module_structs.contains_key(&name) =>
                    {
                        let fields = self
                            .structs
                            .get(&name)
                            .or_else(|| self.module_structs.get(&name))
                            .map(|info| info.fields.clone())
                            .unwrap_or_default();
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
                    // An annotated `Number` result accepts branches that keep
                    // different numeric representations.
                    if matches!(expected, Some(Ty::Number))
                        && then_ty.is_numeric()
                        && else_ty.is_numeric()
                    {
                        Ty::Number
                    } else {
                        self.unify(then_ty, else_ty, expr.span)
                    }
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
                self.closure_boundaries.push(self.scopes.len());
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
                self.closure_boundaries.pop();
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
        if segments.len() == 3
            && segments[0] == "std"
            && segments[1] == "math"
            && is_math_constant(&segments[2])
        {
            return Ty::Float;
        }
        if segments.len() >= 2
            && !self.enums.contains_key(&segments[0])
            && !self.structs.contains_key(&segments[0])
        {
            if let Some((index, rest)) = self.resolve_module_path(segments) {
                if rest.len() == 1 {
                    let name = &rest[0];
                    if self.modules[index].constants.contains_key(name) {
                        if !self.module_visible(index, name) {
                            self.report_hidden(index, name, "constant", span);
                            return Ty::Unknown;
                        }
                        return self.modules[index].constants[name].clone();
                    }
                    if let Some(sig) = self.modules[index].functions.get(name) {
                        if !self.module_visible(index, name) {
                            self.report_hidden(index, name, "function", span);
                            return Ty::Unknown;
                        }
                        return Ty::Function(
                            sig.params.iter().map(|param| param.ty.clone()).collect(),
                            Box::new(sig.ret.clone()),
                            sig.errors.clone(),
                        );
                    }
                    if self.modules[index].has_any_item(name) {
                        if !self.module_visible(index, name) {
                            self.report_hidden(index, name, "declaration", span);
                        } else {
                            self.error(
                                "T011",
                                format!(
                                    "{} has no value `{name}`",
                                    self.modules[index].origin_label()
                                ),
                                span,
                            );
                        }
                    } else {
                        self.error(
                            "T011",
                            format!(
                                "{} has no value `{name}`",
                                self.modules[index].origin_label()
                            ),
                            span,
                        );
                    }
                    return Ty::Unknown;
                }
                if rest.len() == 2 && self.modules[index].enums.contains_key(&rest[0]) {
                    let enum_name = rest[0].clone();
                    let variant_name = rest[1].clone();
                    if !self.module_visible(index, &enum_name) {
                        self.report_hidden(index, &enum_name, "enum", span);
                        return Ty::Unknown;
                    }
                    let module = self.modules[index].clone();
                    if let Some(info) = module.enums.get(&enum_name) {
                        if let Some(variant) = info
                            .variants
                            .iter()
                            .find(|variant| variant.name == variant_name)
                        {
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
                    }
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
                return Ty::Unknown;
            }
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
            if is_math_constant(name) {
                return Ty::Float;
            }
            if let Some(origins) = self.project_ambiguous_values.get(name).cloned() {
                self.report_project_ambiguity(name, &origins, span);
            } else {
                self.error("T011", format!("unknown name `{name}` in this scope"), span);
            }
            return Ty::Unknown;
        }
        // Fields on a constant, local or imported without an alias.
        if segments.len() >= 2 {
            if let Some(ty) = self.consts.get(&segments[0]).cloned() {
                return self.field_chain_on(None, ty, &segments[1..], span);
            }
            let module_index = self.unqualified_modules.iter().copied().find(|index| {
                self.modules[*index].constants.contains_key(&segments[0])
                    && self.module_exposes_unqualified(*index, &segments[0])
            });
            if let Some(index) = module_index {
                let ty = self.modules[index].constants[&segments[0]].clone();
                return self.field_chain_on(Some(index), ty, &segments[1..], span);
            }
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
        if segments.len() == 2 {
            if let Some(origins) = self.project_ambiguous_values.get(&segments[0]).cloned() {
                self.report_project_ambiguity(&segments.join("."), &origins, span);
                return Ty::Unknown;
            }
            if let Some(origins) = self.project_ambiguous_types.get(&segments[0]).cloned() {
                self.report_project_ambiguity(&segments[0], &origins, span);
                return Ty::Unknown;
            }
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
                let left_variant = matches!(left.kind, ExprKind::Variant { .. });
                let right_variant = matches!(right.kind, ExprKind::Variant { .. });
                let (left_ty, right_ty) = if left_variant && !right_variant {
                    let right_ty = self.check_expr(right, None);
                    let left_ty = self.check_expr(left, Some(&right_ty));
                    (left_ty, right_ty)
                } else {
                    let left_ty = self.check_expr(left, None);
                    let expected = right_variant.then_some(&left_ty);
                    let right_ty = self.check_expr(right, expected);
                    (left_ty, right_ty)
                };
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
        // `Number` interoperates with every numeric type in every mode.
        if *left_ty == Ty::Number || *right_ty == Ty::Number {
            let left_ok = matches!(left_ty, Ty::Int | Ty::Float | Ty::Number);
            let right_ok = matches!(right_ty, Ty::Int | Ty::Float | Ty::Number);
            if left_ok && right_ok {
                return Some(Ty::Number);
            }
            return None;
        }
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
            if segments.len() >= 2 {
                if let Some((index, rest)) = self.resolve_module_path(segments) {
                    let module = self.modules[index].clone();
                    if rest.len() == 1 {
                        let member = rest[0].clone();
                        if let Some(sig) = module.functions.get(&member).cloned() {
                            if !self.module_visible(index, &member) {
                                self.report_hidden(index, &member, "function", span);
                                return Ty::Unknown;
                            }
                            let ret = sig.ret.clone();
                            self.remember_types_in_module(index, &ret);
                            for param in &sig.params {
                                self.remember_types_in_module(index, &param.ty);
                            }
                            return self.check_signature_call(&sig, args, span, false);
                        }
                        if let Some(ty) = module.constants.get(&member).cloned() {
                            if !self.module_visible(index, &member) {
                                self.report_hidden(index, &member, "constant", span);
                                return Ty::Unknown;
                            }
                            return self.check_function_value_call(ty, args, span);
                        }
                        if let Some(info) = module.structs.get(&member).cloned() {
                            if !self.module_visible(index, &member) {
                                self.report_hidden(index, &member, "type", span);
                                return Ty::Unknown;
                            }
                            if info.distinct {
                                if let Some(field) = info.fields.first() {
                                    if args.len() != 1 {
                                        self.error(
                                            "T031",
                                            format!("`{member}` needs one argument"),
                                            span,
                                        );
                                    }
                                    if let Some(arg) = args.first() {
                                        let ty = self.check_expr(&arg.value, Some(&field.ty));
                                        self.expect(&ty, &field.ty, arg.value.span);
                                    }
                                    return Ty::Named(member);
                                }
                            }
                            if info.has_constructors {
                                self.remember_module_type(index, &member);
                                return self.check_struct_constructor(&member, &info, args, span);
                            }
                            if info.fields.len() == args.len() && !info.fields.is_empty() {
                                for (field, arg) in info.fields.iter().zip(args.iter()) {
                                    let ty = self.check_expr(&arg.value, Some(&field.ty));
                                    self.expect(&ty, &field.ty, arg.value.span);
                                }
                                return Ty::Named(member);
                            }
                            self.error(
                                "T011",
                                format!("`{member}` is a type, not a function"),
                                span,
                            );
                            return Ty::Unknown;
                        }
                        if module.has_any_item(&member) && !self.module_visible(index, &member) {
                            self.report_hidden(index, &member, "declaration", span);
                        } else {
                            self.error(
                                "T011",
                                format!("{} has no function `{member}`", module.origin_label()),
                                span,
                            );
                        }
                        return Ty::Unknown;
                    }
                    if rest.len() == 2 && module.enums.contains_key(&rest[0]) {
                        let enum_name = rest[0].clone();
                        if !self.module_visible(index, &enum_name) {
                            self.report_hidden(index, &enum_name, "enum", span);
                            return Ty::Unknown;
                        }
                        if let Some(info) = module.enums.get(&enum_name).cloned() {
                            if let Some(variant) = info
                                .variants
                                .iter()
                                .find(|variant| variant.name == rest[1])
                                .cloned()
                            {
                                if args.len() != variant.fields.len() {
                                    self.error(
                                        "T031",
                                        format!(
                                            "variant `{enum_name}.{}` takes {} argument(s), found {}",
                                            rest[1],
                                            variant.fields.len(),
                                            args.len()
                                        ),
                                        span,
                                    );
                                }
                                for (field, arg) in variant.fields.iter().zip(args.iter()) {
                                    let ty = self.check_expr(&arg.value, Some(&field.ty));
                                    self.expect(&ty, &field.ty, arg.value.span);
                                }
                                return Ty::Named(enum_name);
                            }
                        }
                        return self.check_variant_call(&enum_name, &rest[1], args, span);
                    }
                    self.error(
                        "T011",
                        format!("unknown function `{}`", segments.join(".")),
                        span,
                    );
                    return Ty::Unknown;
                }
            }
            if segments.len() == 1 {
                let name = &segments[0];
                // A user-declared function shadows a free builtin with the same
                // name, matching value resolution (`let f = input`).
                if let Some(sig) = self.fns.get(name).cloned() {
                    return self.check_signature_call(&sig, args, span, false);
                }
                if let Some(ty) = self.check_free_builtin(name, args, span) {
                    return ty;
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
                    let target_name = self.resolve_struct_alias_name(name);
                    if target_name != *name {
                        if let Some(target) = self.structs.get(&target_name).cloned() {
                            if target.has_constructors {
                                return self.check_struct_constructor(
                                    &target_name,
                                    &target,
                                    args,
                                    span,
                                );
                            }
                            if target.fields.len() == args.len() && !target.fields.is_empty() {
                                for (field, arg) in target.fields.iter().zip(args.iter()) {
                                    let ty = self.check_expr(&arg.value, Some(&field.ty));
                                    self.expect(&ty, &field.ty, arg.value.span);
                                }
                                return Ty::Named(target_name.clone());
                            }
                        }
                    }
                    if info.has_constructors {
                        return self.check_struct_constructor(name, &info, args, span);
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
                if let Some(origins) = self.project_ambiguous_values.get(name).cloned() {
                    self.report_project_ambiguity(name, &origins, span);
                } else {
                    self.error("T011", format!("unknown function `{name}`"), span);
                }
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
            if segments.len() == 3 && segments[0] == "std" && segments[1] == "math" {
                if let Some(ty) = self.check_math_builtin(&segments[2], args, span) {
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

    fn check_math_builtin(&mut self, name: &str, args: &[Arg], span: Span) -> Option<Ty> {
        const FLOAT_UNARY: &[&str] = &[
            "sqrt", "cbrt", "exp", "ln", "log2", "log10", "sin", "cos", "tan", "asin", "acos",
            "atan", "sinh", "cosh", "tanh", "floor", "ceil", "round", "trunc", "degrees",
            "radians", "sign",
        ];
        const FLOAT_BINARY: &[&str] = &["pow", "atan2", "hypot"];
        const FLOAT_TERNARY: &[&str] = &["lerp", "inverseLerp", "smoothstep"];
        const NON_PURE: &[&str] = &[
            "seed",
            "random",
            "randomRange",
            "randomInt",
            "randomBool",
            "randomNormal",
            "randomGaussian",
        ];
        let known = matches!(
            name,
            "abs"
                | "min"
                | "max"
                | "clamp"
                | "remap"
                | "isNaN"
                | "isInfinite"
                | "gcd"
                | "lcm"
                | "isPrime"
                | "factorial"
                | "seed"
                | "random"
                | "randomRange"
                | "randomInt"
                | "randomBool"
                | "randomNormal"
                | "randomGaussian"
                | "noise"
                | "noise2"
                | "perlin"
                | "perlin2"
                | "fbm"
                | "fbm1"
        ) || FLOAT_UNARY.contains(&name)
            || FLOAT_BINARY.contains(&name)
            || FLOAT_TERNARY.contains(&name);
        if !known {
            return None;
        }
        if self.pure && NON_PURE.contains(&name) {
            self.error(
                "E010",
                format!("a `pure` function cannot call `std.math.{name}`"),
                span,
            );
        }
        let arity = |checker: &mut Self, min: usize, max: usize| {
            if args.len() < min || args.len() > max {
                let expected = if min == max {
                    format!("{min}")
                } else {
                    format!("{min} to {max}")
                };
                checker.error(
                    "T031",
                    format!(
                        "`std.math.{name}` takes {expected} argument(s), found {}",
                        args.len()
                    ),
                    span,
                );
            }
        };
        let float_args = |checker: &mut Self, count: usize| {
            for index in 0..count.min(args.len()) {
                let arg = &args[index];
                let ty = checker.check_expr(&arg.value, Some(&Ty::Float));
                checker.expect(&ty, &Ty::Float, arg.value.span);
            }
            for arg in args.iter().skip(count) {
                checker.check_expr(&arg.value, None);
            }
        };
        let int_args = |checker: &mut Self, count: usize| {
            for index in 0..count.min(args.len()) {
                let arg = &args[index];
                let ty = checker.check_expr(&arg.value, Some(&Ty::Int));
                checker.expect(&ty, &Ty::Int, arg.value.span);
            }
            for arg in args.iter().skip(count) {
                checker.check_expr(&arg.value, None);
            }
        };
        match name {
            "abs" => {
                arity(self, 1, 1);
                if let Some(arg) = args.first() {
                    let ty = self.check_expr(&arg.value, None);
                    match ty {
                        Ty::Int => return Some(Ty::Int),
                        Ty::Float => return Some(Ty::Float),
                        other => {
                            self.error(
                                "T030",
                                format!("`std.math.abs` needs Int or Float, found `{other}`"),
                                arg.value.span,
                            );
                            return Some(Ty::Unknown);
                        }
                    }
                }
                Some(Ty::Unknown)
            }
            "min" | "max" | "clamp" => {
                let count = if name == "clamp" { 3 } else { 2 };
                arity(self, count, count);
                let mut selected = None;
                for index in 0..count.min(args.len()) {
                    let arg = &args[index];
                    let ty = self.check_expr(&arg.value, selected.as_ref());
                    let base = selected.get_or_insert_with(|| ty.clone());
                    if !matches!(ty, Ty::Int | Ty::Float) {
                        self.error(
                            "T030",
                            format!("`std.math.{name}` needs Int or Float, found `{ty}`"),
                            arg.value.span,
                        );
                    } else if *base != ty {
                        self.error(
                            "T030",
                            format!(
                                "`std.math.{name}` needs arguments of the same Int or Float type"
                            ),
                            arg.value.span,
                        );
                    }
                }
                for arg in args.iter().skip(count) {
                    self.check_expr(&arg.value, None);
                }
                Some(selected.unwrap_or(Ty::Unknown))
            }
            "gcd" | "lcm" => {
                arity(self, 2, 2);
                int_args(self, 2);
                Some(Ty::Int)
            }
            "isPrime" => {
                arity(self, 1, 1);
                int_args(self, 1);
                Some(Ty::Bool)
            }
            "factorial" => {
                arity(self, 1, 1);
                int_args(self, 1);
                Some(Ty::Int)
            }
            "isNaN" | "isInfinite" => {
                arity(self, 1, 1);
                float_args(self, 1);
                Some(Ty::Bool)
            }
            "remap" => {
                arity(self, 5, 5);
                float_args(self, 5);
                Some(Ty::Float)
            }
            "seed" => {
                arity(self, 1, 1);
                int_args(self, 1);
                Some(Ty::Unit)
            }
            "random" | "randomGaussian" => {
                arity(self, 0, 0);
                Some(Ty::Float)
            }
            "randomBool" => {
                arity(self, 0, 0);
                Some(Ty::Bool)
            }
            "randomRange" | "randomNormal" => {
                arity(self, 2, 2);
                float_args(self, 2);
                Some(Ty::Float)
            }
            "randomInt" => {
                arity(self, 2, 2);
                int_args(self, 2);
                Some(Ty::Int)
            }
            "noise" | "perlin" => {
                arity(self, 1, 1);
                float_args(self, 1);
                Some(Ty::Float)
            }
            "noise2" | "perlin2" => {
                arity(self, 2, 2);
                float_args(self, 2);
                Some(Ty::Float)
            }
            "fbm" => {
                arity(self, 2, 3);
                float_args(self, 2);
                if let Some(arg) = args.get(2) {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                    self.expect(&ty, &Ty::Int, arg.value.span);
                }
                Some(Ty::Float)
            }
            "fbm1" => {
                arity(self, 1, 2);
                float_args(self, 1);
                if let Some(arg) = args.get(1) {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                    self.expect(&ty, &Ty::Int, arg.value.span);
                }
                Some(Ty::Float)
            }
            other if FLOAT_UNARY.contains(&other) => {
                arity(self, 1, 1);
                float_args(self, 1);
                Some(Ty::Float)
            }
            other if FLOAT_BINARY.contains(&other) => {
                arity(self, 2, 2);
                float_args(self, 2);
                Some(Ty::Float)
            }
            other if FLOAT_TERNARY.contains(&other) => {
                arity(self, 3, 3);
                float_args(self, 3);
                Some(Ty::Float)
            }
            _ => None,
        }
    }

    fn check_free_builtin(&mut self, name: &str, args: &[Arg], span: Span) -> Option<Ty> {
        if let Some(ty) = self.check_math_builtin(name, args, span) {
            return Some(ty);
        }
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

    /// Resolve a transparent alias of a product type to the product name.
    fn resolve_struct_alias_name(&self, name: &str) -> String {
        if self.structs.get(name).is_some_and(|info| !info.alias) {
            return name.to_string();
        }
        if let Some(Ty::Named(target)) = self.aliases.get(name) {
            if self.structs.contains_key(target) {
                return target.clone();
            }
        }
        name.to_string()
    }

    /// Whether a parameter list can accept an argument list by arity and
    /// parameter names (types are checked separately).
    fn params_accept(&self, params: &[ParamInfo], args: &[Arg]) -> bool {
        let mut assigned = vec![false; params.len()];
        let mut next_positional = 0usize;
        for arg in args {
            if let Some(name) = &arg.name {
                let Some(index) = params.iter().position(|param| &param.name == name) else {
                    return false;
                };
                if assigned[index] {
                    return false;
                }
                assigned[index] = true;
            } else {
                while next_positional < params.len() && assigned[next_positional] {
                    next_positional += 1;
                }
                if next_positional >= params.len() {
                    return false;
                }
                assigned[next_positional] = true;
                next_positional += 1;
            }
        }
        params
            .iter()
            .enumerate()
            .all(|(index, param)| assigned[index] || param.has_default)
    }

    fn check_struct_constructor(
        &mut self,
        name: &str,
        info: &StructInfo,
        args: &[Arg],
        span: Span,
    ) -> Ty {
        let candidates: Vec<&Vec<ParamInfo>> = if !info.constructor_params.is_empty() {
            info.constructor_params.iter().collect()
        } else {
            vec![&info.auto_params]
        };
        let chosen = candidates
            .iter()
            .find(|params| self.params_accept(params, args))
            .copied();
        let Some(params) = chosen else {
            let counts: Vec<String> = candidates
                .iter()
                .map(|params| {
                    let required = params.iter().filter(|p| !p.has_default).count();
                    if required == params.len() {
                        params.len().to_string()
                    } else {
                        format!("{required}..{}", params.len())
                    }
                })
                .collect();
            self.error(
                "T031",
                format!(
                    "`{name}` has no constructor that accepts {} argument(s); expected {}",
                    args.len(),
                    counts.join(" or ")
                ),
                span,
            );
            return Ty::Named(name.to_string());
        };
        let sig = FnSig {
            name: name.to_string(),
            params: params.clone(),
            ret: Ty::Named(name.to_string()),
            errors: BTreeSet::new(),
            pure: false,
            unsafe_fn: false,
        };
        self.check_signature_call(&sig, args, span, false)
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
        let variadic = params.last().is_some_and(|param| param.variadic);
        let fixed_len = if variadic {
            params.len() - 1
        } else {
            params.len()
        };
        // Map each argument to a parameter index. Extra positional arguments
        // go to a trailing variadic parameter (for example `TextFormat`).
        let mut assigned: Vec<Option<usize>> = vec![None; params.len()];
        let mut extra_args: Vec<&Arg> = Vec::new();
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
                while next_positional < fixed_len && assigned[next_positional].is_some() {
                    next_positional += 1;
                }
                if next_positional < fixed_len {
                    let index = Some(next_positional);
                    next_positional += 1;
                    index
                } else if variadic {
                    extra_args.push(arg);
                    None
                } else {
                    next_positional += 1;
                    None
                }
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
                if param.ty == Ty::Unknown {
                    self.check_expr(&arg.value, None);
                } else {
                    let ty = self.check_expr(&arg.value, Some(&param.ty));
                    self.expect(&ty, &param.ty, arg.value.span);
                }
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
            } else if !param.has_default && !param.variadic {
                self.error(
                    "T031",
                    format!("missing argument for parameter `{}`", param.name),
                    span,
                );
            }
        }
        for arg in extra_args {
            self.check_expr(&arg.value, None);
        }
        if !variadic && args.len() > params.len() {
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

    fn module_qualified_path(&self, expr: &Expr) -> Option<(usize, Vec<String>)> {
        let segments = expression_path_segments(expr)?;
        if segments.is_empty() {
            return None;
        }
        if self.lookup(&segments[0]).is_some()
            || self.enums.contains_key(&segments[0])
            || self.structs.contains_key(&segments[0])
        {
            return None;
        }
        self.resolve_module_path(&segments)
    }

    fn check_module_value_path(&mut self, index: usize, rest: &[String], span: Span) -> Ty {
        let module = self.modules[index].clone();
        if rest.len() == 1 {
            let name = &rest[0];
            if let Some(ty) = module.constants.get(name) {
                if !self.module_visible(index, name) {
                    self.report_hidden(index, name, "constant", span);
                    return Ty::Unknown;
                }
                return ty.clone();
            }
            if let Some(sig) = module.functions.get(name).cloned() {
                if !self.module_visible(index, name) {
                    self.report_hidden(index, name, "function", span);
                    return Ty::Unknown;
                }
                let ret = sig.ret.clone();
                self.remember_types_in_module(index, &ret);
                return Ty::Function(
                    sig.params.iter().map(|param| param.ty.clone()).collect(),
                    Box::new(sig.ret),
                    sig.errors,
                );
            }
            self.error(
                "T011",
                format!("{} has no value `{name}`", module.origin_label()),
                span,
            );
            return Ty::Unknown;
        }
        if rest.len() == 2 && module.enums.contains_key(&rest[0]) {
            let enum_name = rest[0].clone();
            let variant_name = rest[1].clone();
            if !self.module_visible(index, &enum_name) {
                self.report_hidden(index, &enum_name, "enum", span);
                return Ty::Unknown;
            }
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
            if let Some(info) = module.enums.get(&enum_name) {
                if let Some(variant) = info
                    .variants
                    .iter()
                    .find(|variant| variant.name == variant_name)
                {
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
            }
        }
        // Fields on a module constant, such as `rl.LIGHTGRAY.r`.
        if let Some(ty) = module.constants.get(&rest[0]).cloned() {
            if !self.module_visible(index, &rest[0]) {
                self.report_hidden(index, &rest[0], "constant", span);
                return Ty::Unknown;
            }
            return self.field_chain_on(Some(index), ty, &rest[1..], span);
        }
        self.error(
            "T011",
            format!("unknown name `{}.{}`", module.name, rest.join(".")),
            span,
        );
        Ty::Unknown
    }

    fn field_chain_on(
        &mut self,
        module_index: Option<usize>,
        mut current: Ty,
        fields: &[String],
        span: Span,
    ) -> Ty {
        for field_name in fields {
            let next = match &current {
                Ty::Named(type_name) => {
                    let field_ty = module_index
                        .and_then(|index| self.modules.get(index))
                        .and_then(|module| module.structs.get(type_name))
                        .and_then(|info| {
                            info.fields
                                .iter()
                                .find(|field| field.name == *field_name)
                                .map(|field| field.ty.clone())
                        })
                        .or_else(|| {
                            self.structs.get(type_name).and_then(|info| {
                                info.fields
                                    .iter()
                                    .find(|field| field.name == *field_name)
                                    .map(|field| field.ty.clone())
                            })
                        });
                    match field_ty {
                        Some(ty) => ty,
                        None => {
                            self.error(
                                "T021",
                                format!("`{current}` has no field `{field_name}`"),
                                span,
                            );
                            return Ty::Unknown;
                        }
                    }
                }
                Ty::Record(record_fields) => {
                    match record_fields
                        .iter()
                        .find(|(name, _)| name == field_name)
                        .map(|(_, ty)| ty.clone())
                    {
                        Some(ty) => ty,
                        None => {
                            self.error(
                                "T021",
                                format!("the record has no field `{field_name}`"),
                                span,
                            );
                            return Ty::Unknown;
                        }
                    }
                }
                _ => {
                    self.error("T021", format!("`{current}` has no fields"), span);
                    return Ty::Unknown;
                }
            };
            current = next;
        }
        current
    }

    fn check_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], span: Span) -> Ty {
        if let Some((index, mut rest)) = self.module_qualified_path(receiver) {
            rest.push(name.to_string());
            let module = self.modules[index].clone();
            if rest.len() == 1 {
                let function_name = &rest[0];
                if let Some(sig) = module.functions.get(function_name).cloned() {
                    if !self.module_visible(index, function_name) {
                        self.report_hidden(index, function_name, "function", span);
                        return Ty::Unknown;
                    }
                    let ret = sig.ret.clone();
                    self.remember_types_in_module(index, &ret);
                    return self.check_signature_call(&sig, args, span, false);
                }
                if let Some(ty) = module.constants.get(function_name).cloned() {
                    if !self.module_visible(index, function_name) {
                        self.report_hidden(index, function_name, "constant", span);
                        return Ty::Unknown;
                    }
                    return self.check_function_value_call(ty, args, span);
                }
                if let Some(info) = module.structs.get(function_name).cloned() {
                    if !self.module_visible(index, function_name) {
                        self.report_hidden(index, function_name, "type", span);
                        return Ty::Unknown;
                    }
                    let struct_name = function_name.clone();
                    if info.distinct {
                        if let Some(field) = info.fields.first() {
                            if args.len() != 1 {
                                self.error(
                                    "T031",
                                    format!("`{struct_name}` needs one argument"),
                                    span,
                                );
                            }
                            if let Some(arg) = args.first() {
                                let ty = self.check_expr(&arg.value, Some(&field.ty));
                                self.expect(&ty, &field.ty, arg.value.span);
                            }
                            return Ty::Named(struct_name);
                        }
                    }
                    if info.has_constructors {
                        self.remember_module_type(index, &struct_name);
                        return self.check_struct_constructor(&struct_name, &info, args, span);
                    }
                    if info.fields.len() == args.len() && !info.fields.is_empty() {
                        for (field, arg) in info.fields.iter().zip(args.iter()) {
                            let ty = self.check_expr(&arg.value, Some(&field.ty));
                            self.expect(&ty, &field.ty, arg.value.span);
                        }
                        return Ty::Named(struct_name);
                    }
                    self.error(
                        "T011",
                        format!("`{struct_name}` is a type, not a function"),
                        span,
                    );
                    return Ty::Unknown;
                }
                self.error(
                    "T011",
                    format!("module `{}` has no function `{function_name}`", module.name),
                    span,
                );
                return Ty::Unknown;
            }
            if rest.len() == 2 && module.enums.contains_key(&rest[0]) {
                if !self.module_visible(index, &rest[0]) {
                    self.report_hidden(index, &rest[0], "enum", span);
                    return Ty::Unknown;
                }
                return self.check_variant_call(&rest[0], &rest[1], args, span);
            }
            if module.has_any_item(&rest[0]) && !self.module_visible(index, &rest[0]) {
                self.report_hidden(index, &rest[0], "declaration", span);
            } else {
                self.error(
                    "T011",
                    format!("unknown function `{}.{}`", module.name, rest.join(".")),
                    span,
                );
            }
            return Ty::Unknown;
        }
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
        let mut allow_iter_change = false;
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
            (Ty::List(element), "push") | (Ty::List(element), "add") => {
                self.one_arg(args, element, name, span);
                is_mut = true;
                consumes_args = true;
                Ty::Unit
            }
            (Ty::List(_), "clear") => {
                self.no_args(args, name, span);
                is_mut = true;
                Ty::Unit
            }
            (Ty::List(element), "remove") => {
                self.one_arg(args, element, name, span);
                is_mut = true;
                allow_iter_change = true;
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
        if is_mut && !allow_iter_change {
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
        let mut module_resolved: Option<(String, Vec<FieldInfo>)> = None;
        let normalized = if path.len() >= 2 {
            if let Some((index, rest)) = self.resolve_module_path(path) {
                let module = self.modules[index].clone();
                if rest.len() == 1 && module.structs.contains_key(&rest[0]) {
                    if !self.module_visible(index, &rest[0]) {
                        self.report_hidden(index, &rest[0], "type", span);
                        return Ty::Unknown;
                    }
                    let info = module.structs[&rest[0]].clone();
                    self.remember_module_type(index, &rest[0]);
                    module_resolved = Some((rest[0].clone(), info.fields));
                    Some(rest)
                } else if rest.len() == 2 && module.enums.contains_key(&rest[0]) {
                    if !self.module_visible(index, &rest[0]) {
                        self.report_hidden(index, &rest[0], "enum", span);
                        return Ty::Unknown;
                    }
                    let Some(variant) = module.enums[&rest[0]]
                        .variants
                        .iter()
                        .find(|variant| variant.name == rest[1])
                        .cloned()
                    else {
                        self.error(
                            "T010",
                            format!("unknown type `{}` in a struct literal", path.join(".")),
                            span,
                        );
                        return Ty::Unknown;
                    };
                    self.remember_module_type(index, &rest[0]);
                    module_resolved = Some((rest[0].clone(), variant.fields));
                    Some(rest)
                } else if rest.len() == 1 && module.has_type(&rest[0]) {
                    if !self.module_visible(index, &rest[0]) {
                        self.report_hidden(index, &rest[0], "type", span);
                        return Ty::Unknown;
                    }
                    self.error(
                        "T010",
                        format!("`{}` is an alias, not a struct", rest[0]),
                        span,
                    );
                    return Ty::Unknown;
                } else {
                    self.error(
                        "T010",
                        format!("unknown type `{}` in a struct literal", path.join(".")),
                        span,
                    );
                    return Ty::Unknown;
                }
            } else {
                None
            }
        } else {
            None
        };
        let path: &[String] = normalized.as_deref().unwrap_or(path);
        let (type_name, type_fields) = if let Some((name, fields)) = module_resolved {
            (name, fields)
        } else if path.len() == 1 {
            let name = &path[0];
            let Some(mut info) = self.structs.get(name).cloned() else {
                if let Some(origins) = self.project_ambiguous_types.get(name).cloned() {
                    self.report_project_ambiguity(name, &origins, span);
                } else {
                    self.error(
                        "T010",
                        format!("unknown type `{name}` in a struct literal"),
                        span,
                    );
                }
                return Ty::Unknown;
            };
            let mut resolved_name = name.clone();
            if info.alias {
                if let Some(Ty::Named(target)) = self.aliases.get(name).cloned() {
                    if let Some(target_info) = self.structs.get(&target).cloned() {
                        info = target_info;
                        resolved_name = target;
                    }
                }
                if resolved_name == *name {
                    self.error("T010", format!("`{name}` is an alias, not a struct"), span);
                    return Ty::Unknown;
                }
            }
            if info.has_constructors {
                self.error(
                    "T034",
                    format!("`{resolved_name}` has a constructor; call `{resolved_name}(...)` instead of a struct literal"),
                    span,
                );
                return Ty::Named(resolved_name);
            }
            (resolved_name, info.fields)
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
fn collect_self_assignments(block: &Block, out: &mut HashSet<String>) {
    for stmt in &block.statements {
        collect_stmt_assignments(stmt, out);
    }
    if let Some(tail) = &block.tail {
        collect_expr_assignments(tail, out);
    }
}

fn collect_stmt_assignments(stmt: &Stmt, out: &mut HashSet<String>) {
    match &stmt.kind {
        StmtKind::Assign { place, .. } => {
            if let ExprKind::Field { base, name } = &place.kind {
                if matches!(&base.kind, ExprKind::Path(path) if path.len() == 1 && path[0] == "self")
                {
                    out.insert(name.clone());
                }
            }
        }
        StmtKind::Expr(expr) => collect_expr_assignments(expr, out),
        StmtKind::Let { value, .. } => collect_expr_assignments(value, out),
        StmtKind::Var {
            value: Some(value), ..
        } => collect_expr_assignments(value, out),
        StmtKind::Return(Some(value)) => collect_expr_assignments(value, out),
        StmtKind::Throw(value) => collect_expr_assignments(value, out),
        StmtKind::Defer(block) => collect_self_assignments(block, out),
        StmtKind::Region { block, .. } | StmtKind::Scope { block } => {
            collect_self_assignments(block, out)
        }
        _ => {}
    }
}

fn collect_expr_assignments(expr: &Expr, out: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::If {
            then_block,
            else_branch,
            ..
        } => {
            collect_self_assignments(then_block, out);
            if let Some(branch) = else_branch {
                collect_expr_assignments(branch, out);
            }
        }
        ExprKind::IfLet {
            then_block,
            else_branch,
            ..
        } => {
            collect_self_assignments(then_block, out);
            if let Some(branch) = else_branch {
                collect_expr_assignments(branch, out);
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                collect_expr_assignments(&arm.body, out);
            }
        }
        ExprKind::Loop { block, .. } | ExprKind::While { body: block, .. } => {
            collect_self_assignments(block, out)
        }
        ExprKind::For { body: block, .. } => collect_self_assignments(block, out),
        ExprKind::Block(block) | ExprKind::Unsafe(block) => collect_self_assignments(block, out),
        ExprKind::Catch { block, .. } => collect_self_assignments(block, out),
        _ => {}
    }
}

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

/// Dotted path of a `Path` or nested `Field` expression.
fn is_math_constant(name: &str) -> bool {
    matches!(name, "PI" | "TAU" | "E")
}

fn expression_path_segments(expr: &Expr) -> Option<Vec<String>> {
    match &expr.kind {
        ExprKind::Path(segments) => Some(segments.clone()),
        ExprKind::Field { base, name } => {
            let mut segments = expression_path_segments(base)?;
            segments.push(name.clone());
            Some(segments)
        }
        _ => None,
    }
}

/// Expanded import items, with a fallback for ASTs built without `items`.
fn effective_use_items(declaration: &UseDecl) -> Vec<UseItem> {
    if !declaration.items.is_empty() {
        return declaration.items.clone();
    }
    if declaration.path.is_empty() {
        Vec::new()
    } else {
        vec![UseItem {
            path: declaration.path.clone(),
            glob: false,
            alias: declaration.alias.clone(),
            span: declaration.span,
        }]
    }
}

/// The root binding of a place expression, used for simple alias checks.
fn place_root(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Path(segments) => segments.first().map(String::as_str),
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
        Ty::Int
        | Ty::Float
        | Ty::Number
        | Ty::Bool
        | Ty::Text
        | Ty::Json
        | Ty::Named(_)
        | Ty::Record(_) => true,
        Ty::Option(inner) | Ty::List(inner) => dynamic_target_supported(inner),
        Ty::Map(key, value) => **key == Ty::Text && dynamic_target_supported(value),
        _ => false,
    }
}

/// Build the public API of a library source file. Returns `None` when the
/// source has parse errors. The returned module can be passed to
/// `check_with_modules` so another program can `use` it.
pub fn module_api(name: &str, source: &str) -> Option<ModuleApi> {
    let parsed = parse_program(source);
    if parsed
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.is_error())
    {
        return None;
    }
    let mut checker = Checker::with_modules(&parsed.program, &[]);
    checker.run_with_options(false);
    let mut api = extract_module_api(name, &parsed.program, &checker, false, false);
    api.is_dependency = true;
    if let Some(package) = &parsed.program.package {
        api.package = Some(package.path.join("."));
    }
    Some(api)
}

/// Build a project file API from a parsed program and the current modules.
/// Includes `pub` and `pub(package)` declarations; private items stay local to
/// the declaring file and are never part of an API.
pub(crate) fn project_file_api(
    name: &str,
    program: &Program,
    modules: &[ModuleApi],
    config: CheckConfig,
) -> ModuleApi {
    let mut checker = Checker::with_modules_config(program, modules, config);
    checker.run_with_options(false);
    // Files without an explicit `package` declaration share the default
    // project package, so their top-level declarations are discoverable.
    let include_private = program.package.is_none();
    extract_module_api(name, program, &checker, true, include_private)
}

fn extract_module_api(
    name: &str,
    program: &Program,
    checker: &Checker<'_>,
    include_package_visibility: bool,
    include_private: bool,
) -> ModuleApi {
    let mut api = ModuleApi {
        name: name.to_string(),
        ..ModuleApi::default()
    };
    for item in &program.items {
        let include = item.visibility == Visibility::Public
            || (include_package_visibility && item.visibility == Visibility::Package)
            || (include_private && item.visibility == Visibility::Private);
        if !include {
            continue;
        }
        let package_only = item.visibility == Visibility::Package;
        let mark_package = |item_name: &str, api: &mut ModuleApi| {
            if package_only {
                api.package_items.insert(item_name.to_string());
            }
        };
        match &item.kind {
            ItemKind::Function(function) => {
                if let Some(sig) = checker.fns.get(&function.name) {
                    api.functions.insert(function.name.clone(), sig.clone());
                    mark_package(&function.name, &mut api);
                }
            }
            ItemKind::Constant(constant) => {
                if let Some(ty) = checker.consts.get(&constant.name) {
                    api.constants.insert(constant.name.clone(), ty.clone());
                    mark_package(&constant.name, &mut api);
                }
            }
            ItemKind::Struct(decl) => {
                if let Some(info) = checker.structs.get(&decl.name) {
                    if info.alias {
                        if let Some(ty) = checker.aliases.get(&decl.name) {
                            api.aliases.insert(decl.name.clone(), ty.clone());
                        } else {
                            api.structs.insert(decl.name.clone(), info.clone());
                        }
                    } else {
                        api.structs.insert(decl.name.clone(), info.clone());
                    }
                    for method in &decl.methods {
                        let key = (decl.name.clone(), method.name.clone());
                        if let Some(sig) = checker.methods.get(&key) {
                            api.methods.insert(key, sig.clone());
                        }
                    }
                    mark_package(&decl.name, &mut api);
                } else if let Some(ty) = checker.aliases.get(&decl.name) {
                    api.aliases.insert(decl.name.clone(), ty.clone());
                    mark_package(&decl.name, &mut api);
                }
            }
            ItemKind::Enum(decl) => {
                if let Some(info) = checker.enums.get(&decl.name) {
                    api.enums.insert(decl.name.clone(), info.clone());
                    mark_package(&decl.name, &mut api);
                }
            }
            ItemKind::Extend(decl) => {
                let target = match &decl.target.kind {
                    TypeKind::Path { path, .. } => path.last().cloned(),
                    _ => None,
                };
                let Some(target) = target else {
                    continue;
                };
                for method in &decl.methods {
                    let key = (target.clone(), method.name.clone());
                    if let Some(sig) = checker.methods.get(&key) {
                        api.methods.insert(key, sig.clone());
                    }
                }
            }
            _ => {}
        }
    }
    api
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
    fn rejects_assignment_to_a_captured_closure_variable() {
        let result =
            check_source("fn main() {\n    var x = 1\n    let f = || { x += 2 }\n    f()\n}\n");
        assert!(has_error(&result, "M020"), "{:?}", result.diagnostics);
        let local = check_source(
            "fn main() {\n    let f = || {\n        var x = 1\n        x += 2\n    }\n    f()\n}\n",
        );
        assert!(
            !local.diagnostics.iter().any(|d| d.is_error()),
            "{:?}",
            local.diagnostics
        );
    }

    #[test]
    fn rejects_assignment_through_json_index_or_field() {
        let index = check_source(
            "fn main() throws JsonError {\n    var j = Json.parse(\"{}\")?\n    j[\"a\"] = Json.Null\n}\n",
        );
        assert!(has_error(&index, "T020"), "{:?}", index.diagnostics);
        let field = check_source(
            "fn main() throws JsonError {\n    var j = Json.parse(\"{}\")?\n    j.a = Json.Null\n}\n",
        );
        assert!(has_error(&field, "T020"), "{:?}", field.diagnostics);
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
