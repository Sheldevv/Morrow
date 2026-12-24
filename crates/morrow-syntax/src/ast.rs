//! Abstract syntax tree for Morrow v0.1.
//!
//! The tree keeps byte spans on every item, statement, expression and pattern so
//! that diagnostics, the formatter and the interpreter can point at source.

use morrow_diagnostics::Span;
use serde::{Deserialize, Serialize};

/// Project-level OOP organization mode (`[language] oop_mode` in `morrow.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OopMode {
    Project,
    File,
    #[default]
    Hybrid,
}

impl OopMode {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "project" => Some(OopMode::Project),
            "file" => Some(OopMode::File),
            "hybrid" => Some(OopMode::Hybrid),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OopMode::Project => "project",
            OopMode::File => "file",
            OopMode::Hybrid => "hybrid",
        }
    }

    /// Whether declarations in other project files are discoverable without imports.
    pub fn discovers_project_wide(self) -> bool {
        matches!(self, OopMode::Project | OopMode::Hybrid)
    }

    /// Whether logical `package` declarations and package imports are available.
    pub fn allows_packages(self) -> bool {
        matches!(self, OopMode::Project | OopMode::Hybrid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    Private,
    Public,
    Package,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attribute {
    pub name: String,
    #[serde(default)]
    pub qualifier: Option<String>,
    pub args: Vec<String>,
    pub span: Span,
}

impl Attribute {
    pub fn is(&self, name: &str) -> bool {
        self.name == name
    }

    pub fn is_type_repr_attribute(&self) -> bool {
        matches!(self.name.as_str(), "struct" | "cstruct")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Program {
    #[serde(default)]
    pub file_attributes: Vec<Attribute>,
    #[serde(default)]
    pub default_leniency: crate::leniency::LeniencyConfig,
    /// Kotlin-like logical package: `package game.entities`.
    #[serde(default)]
    pub package: Option<PackageDecl>,
    pub items: Vec<Item>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageDecl {
    pub path: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub attributes: Vec<Attribute>,
    pub visibility: Visibility,
    pub kind: ItemKind,
    pub span: Span,
}

impl Item {
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            ItemKind::Function(function) => Some(&function.name),
            ItemKind::Constant(constant) => Some(&constant.name),
            ItemKind::GlobalVar(variable) => Some(&variable.name),
            ItemKind::Struct(decl) => Some(&decl.name),
            ItemKind::Enum(decl) => Some(&decl.name),
            ItemKind::Trait(decl) => Some(&decl.name),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ItemKind {
    Function(FnDecl),
    Constant(ConstDecl),
    GlobalVar(GlobalVarDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Extend(ExtendDecl),
    Use(UseDecl),
    /// Traits are parsed for grammar coverage; conformance checking is not
    /// implemented yet and is reported in IMPLEMENTATION_STATUS.md.
    Trait(TraitDecl),
    /// `extern`, `static` and top-level `region` are parsed but rejected by the
    /// checker with an explicit "not implemented" diagnostic.
    Unsupported {
        keyword: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FnDecl {
    #[serde(default)]
    pub attributes: Vec<Attribute>,
    pub name: String,
    pub name_span: Span,
    /// Type parameter names for generic functions, methods and `extend` methods.
    /// The checker substitutes them and infers or checks explicit type arguments.
    pub generics: Vec<String>,
    /// Trait bounds on the generic parameters (`fn f<T: Comparable>` or a
    /// `where` clause). Empty for unbounded generic functions.
    #[serde(default)]
    pub bounds: Vec<GenericBound>,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub throws: Vec<TypeExpr>,
    pub body: FnBody,
    pub is_pure: bool,
    pub is_unsafe: bool,
    pub is_comptime: bool,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    /// A trait method declaration without a body. Trait methods with a body
    /// are default methods.
    #[serde(default)]
    pub is_abstract: bool,
    pub span: Span,
}

/// A bound on one type parameter: `T: Comparable + ToText`.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct GenericBound {
    pub param: String,
    pub traits: Vec<TypeExpr>,
}

impl FnDecl {
    pub fn has_self(&self) -> bool {
        self.params.first().is_some_and(|p| p.name == "self")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FnBody {
    Block(Block),
    Expr(Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamMode {
    Value,
    Read,
    Write,
}

impl ParamMode {
    pub fn from_type(ty: &TypeExpr) -> Self {
        match &ty.kind {
            TypeKind::Read(_) => ParamMode::Read,
            TypeKind::Write(_) => ParamMode::Write,
            _ => ParamMode::Value,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub mode: ParamMode,
    pub default: Option<Expr>,
    pub variadic: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConstDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
}

/// A top-level mutable binding: `var score: Number = 0`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GlobalVarDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: Option<TypeExpr>,
    pub value: Option<Expr>,
}

/// Layout guarantee requested for a product type (`@struct`, `@cstruct`).
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StructRepr {
    #[default]
    None,
    /// `@struct`: field-order layout, value semantics, no hidden state.
    Struct,
    /// `@cstruct("CName")` or `extern c type`: C-compatible field order and name.
    CStruct(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StructDecl {
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<String>,
    #[serde(default)]
    pub bounds: Vec<GenericBound>,
    pub kind: StructKind,
    pub fields: Vec<Field>,
    /// Auto-constructor parameters: `class Point(x: Number, y: Number) { ... }`.
    #[serde(default)]
    pub auto_params: Vec<Param>,
    /// Explicit `constructor(...) { ... }` bodies in a `class`.
    #[serde(default)]
    pub constructors: Vec<FnDecl>,
    /// Optional `init { ... }` block that runs after fields are initialized.
    #[serde(default)]
    pub init: Option<Block>,
    /// Methods declared directly in a `class` body.
    #[serde(default)]
    pub methods: Vec<FnDecl>,
    /// Layout request from `@struct`, `@cstruct` or `extern c type`.
    #[serde(default)]
    pub repr: StructRepr,
    /// True for a `class` / `data class` declaration.
    #[serde(default)]
    pub is_class: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum StructKind {
    Product,
    /// `type UserId = distinct Int`
    Distinct(TypeExpr),
    /// `type Handler = fn(..) -> ..`
    Alias(TypeExpr),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub default: Option<Expr>,
    pub public: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnumDecl {
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<String>,
    #[serde(default)]
    pub bounds: Vec<GenericBound>,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    pub name_span: Span,
    pub fields: VariantFields,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum VariantFields {
    Unit,
    Tuple(Vec<TypeExpr>),
    Named(Vec<Field>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TraitDecl {
    pub name: String,
    pub name_span: Span,
    #[serde(default)]
    pub generics: Vec<String>,
    #[serde(default)]
    pub bounds: Vec<GenericBound>,
    /// Supertraits named after `:`: `trait Comparable : Equatable { ... }`.
    #[serde(default)]
    pub supertraits: Vec<TypeExpr>,
    pub methods: Vec<FnDecl>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExtendDecl {
    #[serde(default)]
    pub generics: Vec<String>,
    #[serde(default)]
    pub bounds: Vec<GenericBound>,
    pub target: TypeExpr,
    pub traits: Vec<TypeExpr>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UseDecl {
    /// Legacy first path, kept for existing consumers and single-item imports.
    pub path: Vec<String>,
    pub alias: Option<String>,
    /// Expanded import items; one entry for a plain import, several for braces.
    #[serde(default)]
    pub items: Vec<UseItem>,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UseItem {
    pub path: Vec<String>,
    pub glob: bool,
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TypeExpr {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TypeKind {
    Path {
        path: Vec<String>,
        args: Vec<TypeExpr>,
    },
    Read(Box<TypeExpr>),
    Write(Box<TypeExpr>),
    Function {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
        throws: Vec<TypeExpr>,
    },
    Tuple(Vec<TypeExpr>),
    Array(Box<TypeExpr>, usize),
    Slice(Box<TypeExpr>),
    /// `{K: V}`: concise spelling of `Map<K, V>`.
    Map(Box<TypeExpr>, Box<TypeExpr>),
    Dyn(Vec<String>),
    /// `Text?`: sugar for `Option<Text>`.
    Option(Box<TypeExpr>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    #[serde(default)]
    pub attributes: Vec<Attribute>,
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stmt {
    #[serde(default)]
    pub attributes: Vec<Attribute>,
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum StmtKind {
    Let {
        pattern: Pattern,
        ty: Option<TypeExpr>,
        value: Expr,
        mutable: bool,
    },
    Var {
        name: String,
        name_span: Span,
        ty: Option<TypeExpr>,
        value: Option<Expr>,
    },
    Assign {
        place: Expr,
        op: AssignOp,
        value: Expr,
    },
    Expr(Expr),
    Return(Option<Expr>),
    Throw(Expr),
    Break {
        label: Option<String>,
        value: Option<Expr>,
    },
    Continue {
        label: Option<String>,
    },
    Defer(Block),
    Region {
        name: String,
        block: Block,
    },
    Scope {
        block: Block,
    },
    Item(Item),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TextPart {
    Literal(String),
    Expr { expr: Expr, spec: Option<String> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(Vec<TextPart>),
    Char(char),
    Bytes(Vec<u8>),
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    /// An object literal: `{ name: "Ada", age: 36 }`. Keys are field names.
    Object(Vec<(String, Expr)>),
    /// A map literal: `map { "ada": 36 }`. Keys are text or integer literals.
    MapLit(Vec<(Expr, Expr)>),
    /// `a`, `a.b.c`; a single segment is a local name.
    Path(Vec<String>),
    /// A leading-dot variant such as `.Some(x)`; the expected type decides which
    /// enum it belongs to (spec 01 §1.3).
    Variant {
        name: String,
        args: Vec<Expr>,
    },
    Field {
        base: Box<Expr>,
        name: String,
    },
    /// `value?.field`: read a field through an `Option` and unwrap it.
    OptionalField {
        base: Box<Expr>,
        name: String,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    /// `Json.decode<User>(text)`: explicit type arguments on a call.
    GenericCall {
        path: Vec<String>,
        type_args: Vec<TypeExpr>,
        args: Vec<Arg>,
    },
    MethodCall {
        receiver: Box<Expr>,
        name: String,
        type_args: Vec<TypeExpr>,
        args: Vec<Arg>,
    },
    StructLit {
        path: Vec<String>,
        fields: Vec<(String, Expr)>,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_branch: Option<Box<Expr>>,
    },
    IfLet {
        pattern: Pattern,
        value: Box<Expr>,
        then_block: Block,
        else_branch: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Loop {
        label: Option<String>,
        block: Block,
    },
    While {
        label: Option<String>,
        cond: Box<Expr>,
        body: Block,
    },
    For {
        label: Option<String>,
        /// `for mut item in items` writes the loop variable back to the
        /// collection after every iteration.
        mutable: bool,
        pattern: Pattern,
        iter: Box<Expr>,
        body: Block,
    },
    Block(Block),
    Closure {
        params: Vec<Param>,
        ret: Option<TypeExpr>,
        body: Box<Expr>,
        is_move: bool,
    },
    Try(Box<Expr>),
    Catch {
        expr: Box<Expr>,
        binding: String,
        block: Block,
    },
    Return(Option<Box<Expr>>),
    Throw(Box<Expr>),
    Break {
        label: Option<String>,
        value: Option<Box<Expr>>,
    },
    Continue {
        label: Option<String>,
    },
    Cast {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
    Unsafe(Block),
    /// An explicit spread argument: `sum(...values)`. Valid only in a call
    /// argument list that supplies a variadic parameter.
    Spread(Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Coalesce,
}

impl BinOp {
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq
        )
    }

    pub fn is_logical(self) -> bool {
        matches!(self, BinOp::And | BinOp::Or)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PatternKind {
    Wildcard,
    Binding {
        name: String,
        sub: Option<Box<Pattern>>,
    },
    Literal(PatternLiteral),
    Range {
        start: PatternLiteral,
        end: PatternLiteral,
        inclusive: bool,
    },
    Enum {
        /// `None` for a leading-dot pattern; the scrutinee type supplies it.
        path: Option<Vec<String>>,
        variant: String,
        fields: Vec<Pattern>,
        named: Vec<(String, Pattern)>,
        has_parens: bool,
        has_braces: bool,
    },
    Tuple(Vec<Pattern>),
    Struct {
        path: Vec<String>,
        fields: Vec<(String, Pattern)>,
        rest: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatternLiteral {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Char(char),
}
