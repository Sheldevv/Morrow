//! Direct native code generation for Morrow's core.
//!
//! Scope of this tier, stated plainly: scalar values (`Int`, `Float`, `Bool`,
//! `Text`), functions, constants, bindings, assignment, arithmetic with checked
//! overflow, comparison, `if`, `while`, range `for`, `break`, `continue`,
//! `return`, `print`/`eprintln`/`panic`/`assert`, and string interpolation.
//!
//! Anything outside that set is refused with `N001` and a pointer to the fused
//! build, which executes the full language. Refusing is deliberate: silently
//! compiling a subset with different behaviour would be worse than a clear
//! error.
//!
//! The generated C carries its own runtime at the top of the file. There is no
//! Mangling: `mfn_<name>` for functions, `mv_<name>_<n>` for locals.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use morrow_diagnostics::{Diagnostic, Span};
use morrow_semantics::Ty;
use morrow_syntax::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapKind {
    Fs,
    Assets,
    Args,
    Env,
    System,
    Clock,
    Stdin,
    Stdout,
    Stderr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtType {
    AtomicInt,
    TaskQueue,
    Channel(usize),
    Mutex(usize),
    Image,
    Database,
    TcpStream,
    TcpListener,
    UdpSocket,
    ChildProcess,
    ProcessOutput,
    BufferedReader,
    BufferedWriter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CType {
    Int,
    Float,
    Bool,
    Text,
    /// A C string array (`char **`) or a Morrow `List<Text>` at the FFI boundary.
    TextList,
    /// A C integer pointer/array (`int *`) or a Morrow `List<Int>` at the FFI boundary.
    IntList,
    Unit,
    Struct(usize),
    /// A closure or function value. The index refers to `Codegen::fn_types`.
    Function(usize),
    /// A dynamic numeric value that keeps its integer/float representation.
    Number,
    /// An opaque C pointer (used for `Any` fields such as `Image.data`).
    Pointer,
    /// `Option<T>`; the index refers to `Codegen::option_types`.
    Option(usize),
    /// `Result<T, E>`; the index refers to `Codegen::result_types`.
    Result(usize),
    /// A growable list of structs; the index refers to `Codegen::structs`.
    StructList(usize),
    /// A unit enum; the index refers to `Codegen::enums`.
    Enum(usize),
    /// A payload-carrying enum; the index refers to `Codegen::enums`.
    PayloadEnum(usize),
    /// A growable list whose element type is `Codegen::list_types[index]`.
    List(usize),
    /// A runtime capability value (`Fs`, `Args`, `Env`, `System`, `Clock`, ...).
    Capability(CapKind),
    /// A `Duration` value stored as nanoseconds.
    Duration,
    /// A `DateTime` value (`MDateTime`).
    DateTime,
    /// A dynamic JSON value (`MJson *`).
    Json,
    /// A compiled regular expression (`MRx *`).
    Regex,
    /// An open file stream (`MRFile *`).
    File,
    /// A `TextBuilder` (`MRtTextBuilder *`).
    TextBuilder,
    /// An `ArgParser` (`MRtCliParser *`).
    ArgParser,
    /// Parsed command-line arguments (`MRtCliParsed *`).
    ParsedArgs,
    /// A `Range` value (`MRange`).
    Range,
    /// `Map<K, V>`; the index refers to `Codegen::map_types`.
    Map(usize),
    /// `Set<T>`, `Queue<T>`, `Stack<T>`, `Deque<T>` and `Iterator<T>`;
    /// the index refers to `Codegen::elem_types`.
    Set(usize),
    Queue(usize),
    Stack(usize),
    Deque(usize),
    Iterator(usize),
    /// Extended standard-library runtime values, represented as opaque pointers.
    Ext(ExtType),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FnType {
    params: Vec<CType>,
    ret: CType,
}

struct ClosureThunk {
    name: String,
    params: Vec<CType>,
    ret: CType,
    body: String,
    env_def: String,
    factory: String,
}

#[derive(Clone, Debug)]
struct MethodSig {
    params: Vec<CType>,
    ret: CType,
    c_name: String,
    mut_self: bool,
    throws: Option<CType>,
    param_names: Vec<String>,
    defaults: Vec<Option<Expr>>,
    variadic: bool,
}

/// One imported library module available through `use`.
#[derive(Clone, Debug)]
pub struct NativeModule {
    /// Import names and aliases for this module.
    pub names: Vec<String>,
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    /// Index into the `NativeLibrary` list when the module binds a C library.
    pub library: Option<usize>,
    /// True for a source file of the current project (project-wide declarations).
    pub project: bool,
}

/// C headers and native libraries for one package, selected for the target.
#[derive(Clone, Debug, Default)]
pub struct NativeLibrary {
    pub headers: Vec<(String, Vec<u8>)>,
    pub libraries: Vec<(String, Vec<u8>)>,
    pub dynamic: bool,
    /// Alternate runtime library used when linking the preferred one fails.
    /// For example, a packaged shared library beside a static archive.
    pub fallback: Option<Box<NativeLibrary>>,
}

#[derive(Clone, Debug)]
struct StructDef {
    name: String,
    c_name: String,
    fields: Vec<(String, CType)>,
    defaults: HashMap<String, Expr>,
    valid: bool,
    tuple_like: bool,
    constructors: Vec<FnDecl>,
    init: Option<Block>,
    auto_params: Vec<Param>,
}

#[derive(Clone, Debug)]
struct GlobalDef {
    c_name: String,
    ty: CType,
    mutable: bool,
    value: Option<Expr>,
}

#[derive(Clone, Debug)]
struct EnumDef {
    name: String,
    c_name: String,
    variants: HashMap<String, i64>,
    /// Payload fields per variant in declaration order. Empty for unit variants.
    variant_fields: HashMap<String, Vec<(String, CType)>>,
    is_payload: bool,
    boxed_fields: std::collections::HashSet<String>,
}

#[derive(Clone, Debug)]
struct ForMutContext {
    list_code: String,
    removed_flag: String,
}

#[derive(Clone, Debug)]
struct FnSig {
    params: Vec<CType>,
    ret: CType,
    c_name: String,
    mut_self: bool,
    throws: Option<CType>,
    param_names: Vec<String>,
    defaults: Vec<Option<Expr>>,
    variadic: bool,
}

#[derive(Clone, Debug)]
struct ConstDef {
    ty: CType,
    value: Expr,
}

#[derive(Clone, Debug)]
struct Local {
    c_name: String,
    ty: CType,
}

#[derive(Clone, Debug, Default)]
struct ModuleScope {
    names: Vec<String>,
    structs: HashMap<String, usize>,
    aliases: HashMap<String, CType>,
    functions: HashMap<String, FnSig>,
    constants: HashMap<String, ConstDef>,
}

struct PendingBody {
    module: Option<usize>,
    function: FnDecl,
    signature: FnSig,
    subst: HashMap<String, CType>,
}

struct ExternalWrapper {
    signature: FnSig,
    symbol: String,
}

struct Codegen<'a> {
    types: &'a HashMap<usize, Ty>,
    functions: BTreeMap<String, FnSig>,
    constants: BTreeMap<String, ConstDef>,
    aliases: HashMap<String, CType>,
    structs: Vec<StructDef>,
    main_structs: HashMap<String, usize>,
    modules: Vec<ModuleScope>,
    module_project: Vec<bool>,
    unqualified: Vec<String>,
    qualified: HashMap<String, String>,
    current_module: Option<usize>,
    defers: Vec<Vec<Block>>,
    out: String,
    indent: usize,
    scopes: Vec<HashMap<String, Local>>,
    counter: usize,
    fn_types: RefCell<Vec<FnType>>,
    option_types: RefCell<Vec<CType>>,
    result_types: RefCell<Vec<(CType, CType)>>,
    closures: Vec<ClosureThunk>,
    closure_counter: usize,
    globals: HashMap<String, GlobalDef>,
    global_inits: Vec<String>,
    enums: Vec<EnumDef>,
    main_enums: HashMap<String, usize>,
    for_mut_lists: Vec<ForMutContext>,
    assets: &'a [(String, Vec<u8>)],
    list_types: RefCell<Vec<CType>>,
    methods: HashMap<(usize, String), MethodSig>,
    enum_methods: HashMap<(usize, String), MethodSig>,
    helpers: Vec<String>,
    helper_counter: usize,
    continue_steps: Vec<Option<String>>,
    record_structs: HashMap<String, usize>,
    tuple_structs: HashMap<String, usize>,
    return_types: Vec<CType>,
    json_encoders: HashMap<String, String>,
    json_decoders: HashMap<String, String>,
    map_types: RefCell<Vec<(CType, CType)>>,
    elem_types: RefCell<Vec<CType>>,
    hash_helpers: HashMap<String, String>,
    eq_helpers: HashMap<String, String>,
    type_subst: HashMap<String, CType>,
    generic_functions: HashMap<String, (FnDecl, Option<usize>)>,
    generic_methods: HashMap<(usize, String), (FnDecl, Option<usize>)>,
    generic_enum_methods: HashMap<(usize, String), (FnDecl, Option<usize>)>,
    generic_fn_cache: HashMap<String, String>,
    generic_counter: usize,
    generic_structs: HashMap<String, (StructDecl, Option<usize>)>,
    generic_struct_instances: HashMap<String, usize>,
    generic_struct_substs: HashMap<usize, HashMap<String, CType>>,
}

type Cg<T> = Result<T, Diagnostic>;

pub fn generate(program: &Program, types: &HashMap<usize, Ty>) -> Result<String, Vec<Diagnostic>> {
    generate_with_modules(program, types, &[], &[])
}

pub fn generate_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    modules: &[NativeModule],
    libraries: &[NativeLibrary],
) -> Result<String, Vec<Diagnostic>> {
    generate_with_modules_and_assets(program, types, modules, libraries, &[])
}

pub fn generate_with_modules_and_assets<'a>(
    program: &Program,
    types: &'a HashMap<usize, Ty>,
    modules: &[NativeModule],
    libraries: &[NativeLibrary],
    assets: &'a [(String, Vec<u8>)],
) -> Result<String, Vec<Diagnostic>> {
    let mut generator = Codegen {
        types,
        functions: BTreeMap::new(),
        constants: BTreeMap::new(),
        aliases: HashMap::new(),
        structs: Vec::new(),
        main_structs: HashMap::new(),
        modules: Vec::new(),
        module_project: Vec::new(),
        unqualified: Vec::new(),
        qualified: HashMap::new(),
        current_module: None,
        defers: Vec::new(),
        out: String::new(),
        indent: 0,
        scopes: Vec::new(),
        counter: 0,
        fn_types: RefCell::new(Vec::new()),
        option_types: RefCell::new(Vec::new()),
        result_types: RefCell::new(Vec::new()),
        closures: Vec::new(),
        closure_counter: 0,
        globals: HashMap::new(),
        global_inits: Vec::new(),
        enums: Vec::new(),
        main_enums: HashMap::new(),
        for_mut_lists: Vec::new(),
        assets,
        list_types: RefCell::new(Vec::new()),
        methods: HashMap::new(),
        enum_methods: HashMap::new(),
        helpers: Vec::new(),
        helper_counter: 0,
        continue_steps: Vec::new(),
        record_structs: HashMap::new(),
        json_encoders: HashMap::new(),
        json_decoders: HashMap::new(),
        map_types: RefCell::new(Vec::new()),
        elem_types: RefCell::new(Vec::new()),
        hash_helpers: HashMap::new(),
        eq_helpers: HashMap::new(),
        tuple_structs: HashMap::new(),
        return_types: Vec::new(),
        type_subst: HashMap::new(),
        generic_functions: HashMap::new(),
        generic_methods: HashMap::new(),
        generic_enum_methods: HashMap::new(),
        generic_fn_cache: HashMap::new(),
        generic_counter: 0,
        generic_structs: HashMap::new(),
        generic_struct_instances: HashMap::new(),
        generic_struct_substs: HashMap::new(),
    };
    match generator.compile(program, modules, libraries) {
        Ok(()) => Ok(generator.out),
        Err(diagnostic) => Err(vec![diagnostic]),
    }
}

fn panic_message(function: &FnDecl) -> Option<String> {
    let FnBody::Block(block) = &function.body else {
        return None;
    };
    let call = if block.statements.len() == 1 && block.tail.is_none() {
        let StmtKind::Expr(expr) = &block.statements[0].kind else {
            return None;
        };
        expr
    } else if block.statements.is_empty() {
        block.tail.as_ref()?
    } else {
        return None;
    };
    let ExprKind::Call { callee, args } = &call.kind else {
        return None;
    };
    let ExprKind::Path(path) = &callee.kind else {
        return None;
    };
    if path.len() != 1 || path[0] != "panic" || args.len() != 1 {
        return None;
    }
    let ExprKind::Text(parts) = &args[0].value.kind else {
        return None;
    };
    let text: String = parts
        .iter()
        .filter_map(|part| match part {
            TextPart::Literal(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    Some(text)
}

fn collect_uses(program: &Program) -> (Vec<String>, HashMap<String, String>) {
    let mut unqualified = Vec::new();
    let mut qualified = HashMap::new();
    for item in &program.items {
        let ItemKind::Use(declaration) = &item.kind else {
            continue;
        };
        if declaration.items.is_empty() {
            if declaration.path.len() == 1 {
                match &declaration.alias {
                    Some(alias) => {
                        qualified.insert(alias.clone(), declaration.path[0].clone());
                    }
                    None => unqualified.push(declaration.path[0].clone()),
                }
            }
            continue;
        }
        for entry in &declaration.items {
            if entry.path.len() != 1 || entry.glob {
                continue;
            }
            let alias = entry.alias.clone().or_else(|| declaration.alias.clone());
            match alias {
                Some(alias) => {
                    qualified.insert(alias, entry.path[0].clone());
                }
                None => unqualified.push(entry.path[0].clone()),
            }
        }
    }
    (unqualified, qualified)
}

fn callee_path(callee: &Expr) -> Option<Vec<String>> {
    match &callee.kind {
        ExprKind::Path(path) => Some(path.clone()),
        ExprKind::Field { base, name } => {
            if let ExprKind::Path(path) = &base.kind {
                let mut full = path.clone();
                full.push(name.clone());
                Some(full)
            } else {
                None
            }
        }
        _ => None,
    }
}

impl<'a> Codegen<'a> {
    fn compile(
        &mut self,
        program: &Program,
        modules: &[NativeModule],
        libraries: &[NativeLibrary],
    ) -> Cg<()> {
        if !program
            .items
            .iter()
            .any(|item| matches!(&item.kind, ItemKind::Function(f) if f.name == "main"))
        {
            return Err(Diagnostic::error(
                "N002",
                "the native backend needs a `fn main()`",
                program.span,
            )
            .with_note(
                "a test-only file becomes an image with `morrow build --bytecode` or `--fused`",
            ));
        }
        let (unqualified, qualified) = collect_uses(program);
        self.unqualified = unqualified;
        self.qualified = qualified;
        let mut pending: Vec<PendingBody> = Vec::new();
        let mut externals: Vec<ExternalWrapper> = Vec::new();
        for module in modules.iter() {
            self.modules.push(ModuleScope {
                names: module.names.clone(),
                ..ModuleScope::default()
            });
            self.module_project.push(module.project);
        }
        for (index, module) in modules.iter().enumerate() {
            self.collect_structs_from(&module.program, Some(index))?;
        }
        self.collect_structs_from(program, None)?;
        self.register_builtin_error_enums();
        for module in modules.iter() {
            self.collect_record_types(&module.program)?;
        }
        self.collect_record_types(program)?;
        self.specialize_generic_structs()?;
        for module in modules.iter() {
            self.collect_late_aliases(&module.program, None)?;
        }
        self.collect_late_aliases(program, None)?;
        self.collect_main(program)?;
        for (index, module) in modules.iter().enumerate() {
            self.collect_module(index, module, &mut pending, &mut externals);
            self.collect_methods_from(&module.program, Some(index), &mut pending)?;
        }
        self.collect_methods_from(program, None, &mut pending)?;
        self.build_global_inits(program)?;
        let mut main_pending = Vec::new();
        for item in &program.items {
            let ItemKind::Function(function) = &item.kind else {
                continue;
            };
            let Some(signature) = self.functions.get(&function.name).cloned() else {
                continue;
            };
            main_pending.push(PendingBody {
                module: None,
                function: function.clone(),
                signature,
                subst: HashMap::new(),
            });
        }
        let bodies = self.compile_bodies(&mut pending, &main_pending)?;
        self.assemble(
            modules,
            libraries,
            &pending,
            &main_pending,
            &externals,
            &bodies,
        );
        Ok(())
    }

    fn compile_bodies(
        &mut self,
        pending: &mut Vec<PendingBody>,
        main_pending: &[PendingBody],
    ) -> Cg<HashMap<String, String>> {
        let mut active: HashSet<String> = pending
            .iter()
            .map(|item| item.signature.c_name.clone())
            .collect();
        let mut bodies: HashMap<String, String> = HashMap::new();
        loop {
            let mut failed: Vec<String> = Vec::new();
            for item in pending.iter() {
                if !active.contains(&item.signature.c_name) {
                    continue;
                }
                self.current_module = item.module;
                self.type_subst = item.subst.clone();
                match self.compile_function(&item.function, &item.signature) {
                    Ok(body) => {
                        bodies.insert(item.signature.c_name.clone(), body);
                    }
                    Err(_) => failed.push(item.signature.c_name.clone()),
                }
            }
            self.current_module = None;
            if failed.is_empty() {
                break;
            }
            for name in &failed {
                active.remove(name);
                if let Some(item) = pending.iter().find(|item| &item.signature.c_name == name) {
                    if let Some(module) = item.module {
                        self.modules[module].functions.remove(&item.function.name);
                    }
                }
                bodies.remove(name);
            }
            if active.is_empty() {
                break;
            }
        }
        pending.retain(|item| active.contains(&item.signature.c_name));
        let mut main_bodies = HashMap::new();
        for item in main_pending.iter() {
            self.current_module = None;
            self.type_subst = item.subst.clone();
            let body = self.compile_function(&item.function, &item.signature)?;
            main_bodies.insert(item.signature.c_name.clone(), body);
        }
        bodies.extend(main_bodies);
        Ok(bodies)
    }

    fn assemble(
        &mut self,
        modules: &[NativeModule],
        libraries: &[NativeLibrary],
        pending: &[PendingBody],
        main_pending: &[PendingBody],
        externals: &[ExternalWrapper],
        bodies: &HashMap<String, String>,
    ) {
        let mut out = String::new();
        out.push_str(RUNTIME_C);
        out.push('\n');
        let mut includes: Vec<String> = Vec::new();
        for module in modules {
            if let Some(index) = module.library {
                if let Some(library) = libraries.get(index) {
                    for (name, _) in &library.headers {
                        if name.ends_with(".h") && !includes.contains(name) {
                            includes.push(name.clone());
                        }
                    }
                }
            }
        }
        for name in &includes {
            out.push_str(&format!("#include <{name}>\n"));
        }
        if !includes.is_empty() {
            out.push('\n');
        }
        self.emit_assets(&mut out);
        for def in self.enums.iter().filter(|def| !def.is_payload) {
            let variants = def
                .variants
                .iter()
                .map(|(name, tag)| format!("    {}_{} = {tag}", def.c_name, sanitize(name)))
                .collect::<Vec<_>>()
                .join(",\n");
            out.push_str(&format!(
                "typedef enum {} {{\n{variants}\n}} {};\n\n",
                def.c_name, def.c_name
            ));
        }
        let mut forwards = String::new();
        for index in &self.struct_emit_order() {
            let c_name = &self.structs[*index].c_name;
            forwards.push_str(&format!("typedef struct {c_name} {c_name};\n"));
        }
        for def in self.enums.iter().filter(|def| def.is_payload) {
            forwards.push_str(&format!("typedef struct {} {};\n", def.c_name, def.c_name));
        }
        if !forwards.is_empty() {
            out.push_str(&forwards);
            out.push('\n');
        }
        self.emit_type_typedefs(&mut out);
        if !self.structs.is_empty() || self.enums.iter().any(|def| def.is_payload) {
            out.push('\n');
        }
        for def in self.enums.iter().filter(|def| def.is_payload) {
            let mut tags = String::new();
            let mut members = String::new();
            let mut variants: Vec<(&String, &i64)> = def.variants.iter().collect();
            variants.sort_by_key(|(_, tag)| **tag);
            for (variant, tag) in &variants {
                tags.push_str(&format!(
                    "    {}_tag_{} = {tag},\n",
                    def.c_name,
                    sanitize(variant)
                ));
                if let Some(fields) = def.variant_fields.get(*variant) {
                    let enum_index = self
                        .enums
                        .iter()
                        .position(|candidate| candidate.c_name == def.c_name)
                        .unwrap_or(usize::MAX);
                    let parts = fields
                        .iter()
                        .map(|(name, ty)| {
                            if Self::enum_field_is_boxed(enum_index, *ty) {
                                format!("        {} *f_{};", self.c_type_name(*ty), sanitize(name))
                            } else {
                                format!("        {} f_{};", self.c_type_name(*ty), sanitize(name))
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    members.push_str(&format!(
                        "        struct {{\n{parts}\n        }} v_{};\n",
                        sanitize(variant)
                    ));
                }
            }
            if members.is_empty() {
                members.push_str("        int unused;\n");
            }
            out.push_str(&format!(
                "enum {}_tag_values {{\n{tags}}};\ntypedef struct {} {{\n    int tag;\n    union {{\n{members}    }} u;\n}} {};\n\n",
                def.c_name, def.c_name, def.c_name
            ));
        }
        for index in self.struct_emit_order() {
            let fields = self.structs[index]
                .fields
                .iter()
                .map(|(name, ty)| format!("    {} {};", self.c_type_name(*ty), name))
                .collect::<Vec<_>>()
                .join("\n");
            let c_name = self.structs[index].c_name.clone();
            out.push_str(&format!(
                "typedef struct {c_name} {{\n{fields}\n}} {c_name};\n\n"
            ));
        }
        self.emit_result_typedefs(&mut out);
        self.emit_type_helpers(&mut out);
        for item in pending {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for item in main_pending {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for item in externals {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for thunk in &self.closures {
            let mut params = vec!["void *".to_string()];
            params.extend(thunk.params.iter().map(|ty| self.c_type_name(*ty)));
            out.push_str(&format!(
                "static {} {}({});\n",
                self.c_type_name(thunk.ret),
                thunk.name,
                params.join(", ")
            ));
        }
        for helper in &self.helpers {
            if let Some(brace) = helper.find('{') {
                out.push_str(helper[..brace].trim_end());
                out.push_str(";\n");
            }
        }
        for helper in &self.helpers {
            out.push_str(helper);
            out.push('\n');
        }
        for thunk in &self.closures {
            out.push_str(&thunk.env_def);
            out.push_str(&thunk.factory);
        }
        out.push('\n');
        for global in self.globals.values() {
            out.push_str(&format!(
                "static {} {};\n",
                self.c_type_name(global.ty),
                global.c_name
            ));
        }
        if !self.globals.is_empty() {
            out.push('\n');
        }
        out.push_str("/* generated by the Morrow native backend */\n");
        for item in pending {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for item in main_pending {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for item in externals {
            out.push_str(&self.prototype(&item.signature));
            out.push('\n');
        }
        for thunk in &self.closures {
            let mut params = vec!["void *".to_string()];
            params.extend(thunk.params.iter().map(|ty| self.c_type_name(*ty)));
            out.push_str(&format!(
                "static {} {}({});\n",
                self.c_type_name(thunk.ret),
                thunk.name,
                params.join(", ")
            ));
        }
        out.push('\n');
        for item in pending {
            if let Some(body) = bodies.get(&item.signature.c_name) {
                out.push_str(body);
                out.push('\n');
            }
        }
        for item in main_pending {
            if let Some(body) = bodies.get(&item.signature.c_name) {
                out.push_str(body);
                out.push('\n');
            }
        }
        for item in externals {
            out.push_str(&self.external_wrapper(item));
            out.push('\n');
        }
        for thunk in &self.closures {
            out.push_str(&thunk.body);
            out.push('\n');
        }
        out.push_str("static void m_globals_init(void) {\n");
        for line in &self.global_inits {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("}\n\n");
        out.push_str("int main(int argc, char **argv) {\n");
        out.push_str("    m_rt_args_reset(argc, argv, 1);\n");
        for (index, (name, bytes)) in self.assets.iter().enumerate() {
            let len = if bytes.is_empty() { 0 } else { bytes.len() };
            out.push_str(&format!(
                "    m_rt_assets_register({}, m_asset_data_{}, (size_t){});\n",
                c_string_literal(name),
                index,
                len
            ));
        }
        if !self.assets.is_empty() {
            out.push_str("    m_assets_prepare();\n");
        }
        out.push_str("    m_globals_init();\n");
        let main_sig = self.functions.get("main").cloned();
        let has_value = main_sig
            .as_ref()
            .is_some_and(|signature| signature.ret == CType::Int);
        let arg_values = main_sig
            .as_ref()
            .map(|signature| {
                signature
                    .params
                    .iter()
                    .map(|ty| match ty {
                        CType::Capability(_) => "0".to_string(),
                        _ => "0".to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if has_value {
            out.push_str(&format!("    (void)mfn_main({arg_values});\n"));
        } else {
            out.push_str(&format!("    mfn_main({arg_values});\n"));
        }
        out.push_str("    return 0;\n}\n");
        self.out = out;
    }

    fn emit_assets(&self, out: &mut String) {
        if self.assets.is_empty() {
            return;
        }
        for (index, (_, bytes)) in self.assets.iter().enumerate() {
            out.push_str(&format!(
                "static const unsigned char m_asset_data_{index}[] = {{\n"
            ));
            for chunk in bytes.chunks(20) {
                out.push_str("    ");
                for byte in chunk {
                    out.push_str(&format!("0x{byte:02x}, "));
                }
                out.push('\n');
            }
            if bytes.is_empty() {
                out.push_str("    0\n");
            }
            out.push_str("};\n");
        }
        out.push_str(
            "typedef struct { const char *name; const unsigned char *data; size_t len; } MAsset;\n",
        );
        out.push_str("static const MAsset m_assets[] = {\n");
        for (index, (name, bytes)) in self.assets.iter().enumerate() {
            let literal = c_string_literal(name);
            let len = if bytes.is_empty() { 0 } else { bytes.len() };
            out.push_str(&format!(
                "    {{ {literal}, m_asset_data_{index}, (size_t){len} }},\n"
            ));
        }
        out.push_str("};\n");
        out.push_str(&format!(
            "static const size_t m_asset_count = {};\n",
            self.assets.len()
        ));
        out.push_str(r#"
#ifdef _WIN32
#define M_ASSET_MKDIR(path) _mkdir(path)
#define M_ASSET_CHDIR(path) _chdir(path)
#define M_ASSET_RMDIR(path) _rmdir(path)
#define M_ASSET_GETCWD(buf, size) _getcwd((buf), (size))
#else
#define M_ASSET_MKDIR(path) mkdir((path), 0700)
#define M_ASSET_CHDIR(path) chdir(path)
#define M_ASSET_RMDIR(path) rmdir(path)
#define M_ASSET_GETCWD(buf, size) getcwd((buf), (size))
#endif

static char m_asset_root[1024];
static char m_asset_original_cwd[1024];

static void m_assets_cleanup(void) {
    if (!m_asset_root[0]) return;
    if (m_asset_original_cwd[0]) {
        int chdir_result = M_ASSET_CHDIR(m_asset_original_cwd);
        (void)chdir_result;
    }
    for (size_t index = 0; index < m_asset_count; index++) {
        char path[2048];
        snprintf(path, sizeof(path), "%s/%s", m_asset_root, m_assets[index].name);
        remove(path);
    }
    for (size_t index = 0; index < m_asset_count; index++) {
        char relative[1024];
        snprintf(relative, sizeof(relative), "%s", m_assets[index].name);
        for (;;) {
            char *slash = strrchr(relative, '/');
            if (!slash) break;
            *slash = '\0';
            char path[2048];
            snprintf(path, sizeof(path), "%s/%s", m_asset_root, relative);
            M_ASSET_RMDIR(path);
        }
    }
    M_ASSET_RMDIR(m_asset_root);
    m_asset_root[0] = '\0';
}

static void m_assets_prepare(void) {
    const char *base = getenv("TMPDIR");
    if (!base || !*base) base = getenv("TEMP");
    if (!base || !*base) base = getenv("TMP");
#ifdef _WIN32
    if (!base || !*base) base = ".";
#else
    if (!base || !*base) base = "/tmp";
#endif
    if (!M_ASSET_GETCWD(m_asset_original_cwd, sizeof(m_asset_original_cwd))) {
        m_asset_original_cwd[0] = '\0';
    }
    unsigned long stamp = (unsigned long)time(NULL);
    unsigned long pid = 0;
#ifdef _WIN32
    pid = (unsigned long)_getpid();
#else
    pid = (unsigned long)getpid();
#endif
    m_asset_root[0] = '\0';
    for (unsigned attempt = 0; attempt < 1000; attempt++) {
        snprintf(m_asset_root, sizeof(m_asset_root), "%s/morrow-assets-%lu-%lu-%u", base, pid, stamp, attempt);
        if (M_ASSET_MKDIR(m_asset_root) == 0) break;
        m_asset_root[0] = '\0';
    }
    if (!m_asset_root[0]) {
        fputs("morrow: cannot create a temporary directory for embedded assets\n", stderr);
        exit(1);
    }
    atexit(m_assets_cleanup);
    for (size_t index = 0; index < m_asset_count; index++) {
        char path[2048];
        snprintf(path, sizeof(path), "%s/%s", m_asset_root, m_assets[index].name);
        for (char *cursor = path + strlen(m_asset_root) + 1; *cursor; cursor++) {
            if (*cursor == '/') {
                *cursor = '\0';
                M_ASSET_MKDIR(path);
                *cursor = '/';
            }
        }
        FILE *file = fopen(path, "wb");
        if (!file) {
            fprintf(stderr, "morrow: cannot write embedded asset `%s`\n", m_assets[index].name);
            exit(1);
        }
        if (m_assets[index].len && fwrite(m_assets[index].data, 1, m_assets[index].len, file) != m_assets[index].len) {
            fclose(file);
            fprintf(stderr, "morrow: cannot write embedded asset `%s`\n", m_assets[index].name);
            exit(1);
        }
        fclose(file);
    }
    if (M_ASSET_CHDIR(m_asset_root) != 0) {
        fputs("morrow: cannot use the temporary directory for embedded assets\n", stderr);
        exit(1);
    }
}

"#);
    }

    fn eq_code(&self, ty: CType, left: &str, right: &str) -> String {
        match ty {
            CType::Int | CType::Bool | CType::Float | CType::Enum(_) | CType::Pointer
            | CType::Duration | CType::Capability(_) => {
                format!("(({left}) == ({right}))")
            }
            CType::Range => format!("((({left}).start == ({right}).start && ({left}).end == ({right}).end && ({left}).inclusive == ({right}).inclusive))"),
            CType::Map(_) | CType::Queue(_) | CType::Stack(_) | CType::Deque(_)
            | CType::Iterator(_) => format!("(({left}) == ({right}))"),
            CType::DateTime => format!("m_rt_datetime_eq(({left}), ({right}))"),
            CType::Json => format!("m_rt_json_equals(({left}), ({right}))"),
            CType::Regex | CType::File | CType::TextBuilder | CType::ArgParser | CType::ParsedArgs | CType::Ext(_) => {
                format!("(({left}) == ({right}))")
            }
            CType::PayloadEnum(index) => {
                let def = &self.enums[index];
                let mut checks = Vec::new();
                for variant in def.variants.keys() {
                    let Some(tag) = self.enum_tag_name(index, variant) else { continue };
                    let Some(fields) = def.variant_fields.get(variant) else {
                        checks.push(format!("(({left}).tag == {tag} && ({right}).tag == {tag})"));
                        continue;
                    };
                    let mut parts = Vec::new();
                    for (name, ty) in fields {
                        if Self::enum_field_is_boxed(index, *ty) {
                            let access = format!(".u.v_{}.f_{}", sanitize(variant), sanitize(name));
                            let l = format!("(*(({left}){access}))");
                            let r = format!("(*(({right}){access}))");
                            parts.push(self.eq_code(*ty, &l, &r));
                        } else {
                            let access = format!(".u.v_{}.f_{}", sanitize(variant), sanitize(name));
                            parts.push(self.eq_code(*ty, &format!("({left}){access}"), &format!("({right}){access}")));
                        }
                    }
                    if parts.is_empty() {
                        checks.push(format!("(({left}).tag == {tag} && ({right}).tag == {tag})"));
                    } else {
                        checks.push(format!("(({left}).tag == {tag} && ({right}).tag == {tag} && {})", parts.join(" && ")));
                    }
                }
                if checks.is_empty() { "false".into() } else { format!("({})", checks.join(" || ")) }
            }
            CType::Number => format!("m_num_eq(({left}), ({right}))"),
            CType::Text => format!("m_text_eq(({left}), ({right}))"),
            CType::Set(id) => format!("m_eq_set_{id}(({left}), ({right}))"),
            CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_) => {
                if let Some((_, prefix, _, _)) = self.list_info(ty) {
                    format!("{prefix}_eq(({left}), ({right}))")
                } else {
                    format!("(({left}).len == ({right}).len)")
                }
            }
            CType::Result(id) => {
                let (ok, err) = self.result_types.borrow()[id];
                format!(
                    "((({left}).ok == ({right}).ok) && (({left}).ok ? ({}) : ({})))",
                    self.eq_code(ok, &format!("({left}).ok_value"), &format!("({right}).ok_value")),
                    self.eq_code(err, &format!("({left}).err_value"), &format!("({right}).err_value"))
                )
            }
            CType::Option(id) => {
                let inner = self.option_types.borrow()[id];
                format!(
                    "((({left}).present == ({right}).present) && (!({left}).present || {}))",
                    if inner == CType::Text {
                        format!("m_text_eq(*({left}).value, *({right}).value)")
                    } else {
                        self.eq_code(
                            inner,
                            &format!("*({left}).value"),
                            &format!("*({right}).value"),
                        )
                    }
                )
            }
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let checks = fields
                    .iter()
                    .map(|(name, field_ty)| {
                        self.eq_code(
                            *field_ty,
                            &format!("({left}).{name}"),
                            &format!("({right}).{name}"),
                        )
                    })
                    .collect::<Vec<_>>();
                if checks.is_empty() {
                    "true".into()
                } else {
                    checks.join(" && ")
                }
            }
            _ => format!("(({left}) == ({right}))"),
        }
    }

    fn emit_type_typedefs(&self, out: &mut String) {
        fn visit(
            this: &Codegen<'_>,
            ty: CType,
            options: &[CType],
            results: &[(CType, CType)],
            lists: &[CType],
            done_options: &mut [bool],
            done_results: &mut [bool],
            done_lists: &mut [bool],
            out: &mut String,
        ) {
            match ty {
                CType::Option(id) => {
                    if done_options[id] {
                        return;
                    }
                    done_options[id] = true;
                    visit(
                        this,
                        options[id],
                        options,
                        results,
                        lists,
                        done_options,
                        done_results,
                        done_lists,
                        out,
                    );
                    let inner = this.c_type_name(options[id]);
                    out.push_str(&format!(
                        "typedef struct mopt_{id} {{ bool present; {inner} *value; }} mopt_{id};\n"
                    ));
                }
                CType::List(id) => {
                    if done_lists[id] {
                        return;
                    }
                    done_lists[id] = true;
                    visit(
                        this,
                        lists[id],
                        options,
                        results,
                        lists,
                        done_options,
                        done_results,
                        done_lists,
                        out,
                    );
                    let inner = this.c_type_name(lists[id]);
                    out.push_str(&format!(
                        "typedef struct {{ size_t len; size_t cap; {inner} *items; }} mlist_{id};\n"
                    ));
                }
                _ => {}
            }
        }
        let options = self.option_types.borrow().clone();
        let results = self.result_types.borrow().clone();
        let lists = self.list_types.borrow().clone();
        let mut done_options = vec![false; options.len()];
        let _ = &results;
        let mut done_results = vec![false; results.len()];
        let mut done_lists = vec![false; lists.len()];
        for index in 0..options.len() {
            visit(
                self,
                CType::Option(index),
                &options,
                &results,
                &lists,
                &mut done_options,
                &mut done_results,
                &mut done_lists,
                out,
            );
        }
        for index in 0..lists.len() {
            visit(
                self,
                CType::List(index),
                &options,
                &results,
                &lists,
                &mut done_options,
                &mut done_results,
                &mut done_lists,
                out,
            );
        }
        for index in 0..self.map_types.borrow().len() {
            out.push_str(&format!("typedef MRtMap mmap_{index};\n"));
        }
        let elem_len = self.elem_types.borrow().len();
        for index in 0..elem_len {
            out.push_str(&format!("typedef MRtSet mset_{index};\n"));
            out.push_str(&format!("typedef MRtDeque mqueue_{index};\n"));
            out.push_str(&format!("typedef MRtDeque mstack_{index};\n"));
            out.push_str(&format!("typedef MRtDeque mdeque_{index};\n"));
            out.push_str(&format!("typedef MRtIter miter_{index};\n"));
        }
        let mut struct_lists = String::new();
        for index in &self.struct_emit_order() {
            let c_name = &self.structs[*index].c_name;
            struct_lists.push_str(&format!(
                "typedef struct {{ size_t len; size_t cap; {c_name} *items; }} mlist_{c_name};\n"
            ));
        }
        if !struct_lists.is_empty() {
            out.push_str(&struct_lists);
        }
        if !options.is_empty()
            || !results.is_empty()
            || !lists.is_empty()
            || !self.structs.is_empty()
        {
            out.push('\n');
        }
    }

    fn format_supported(&self, ty: CType) -> bool {
        self.format_supported_inner(ty, &mut Vec::new())
    }

    fn format_supported_inner(&self, ty: CType, visiting: &mut Vec<CType>) -> bool {
        match ty {
            CType::Unit
            | CType::Function(_)
            | CType::Pointer
            | CType::Capability(_)
            | CType::Regex
            | CType::File
            | CType::ArgParser
            | CType::ParsedArgs
            | CType::Iterator(_) => false,
            CType::Map(id) => {
                let (k, v) = self.map_types.borrow()[id];
                self.format_supported_inner(k, visiting) && self.format_supported_inner(v, visiting)
            }
            CType::Set(id) | CType::Queue(id) | CType::Stack(id) | CType::Deque(id) => {
                let inner = self.elem_types.borrow()[id];
                self.format_supported_inner(inner, visiting)
            }
            CType::Duration | CType::DateTime | CType::Json | CType::TextBuilder | CType::Range => {
                true
            }
            CType::Result(id) => {
                let (ok, err) = self.result_types.borrow()[id];
                self.format_supported_inner(ok, visiting)
                    && self.format_supported_inner(err, visiting)
            }
            CType::Struct(index) => {
                if visiting.contains(&ty) {
                    return true;
                }
                visiting.push(ty);
                let ok = self.structs[index]
                    .fields
                    .iter()
                    .all(|(_, field)| self.format_supported_inner(*field, visiting));
                visiting.pop();
                ok
            }
            CType::Option(id) => {
                let inner = self.option_types.borrow()[id];
                self.format_supported_inner(inner, visiting)
            }
            CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_) => {
                if visiting.contains(&ty) {
                    return true;
                }
                let Some((element, _, _, _)) = self.list_info(ty) else {
                    return false;
                };
                visiting.push(ty);
                let ok = self.format_supported_inner(element, visiting);
                visiting.pop();
                ok
            }
            _ => true,
        }
    }

    fn orderable(&self, ty: CType) -> bool {
        matches!(
            ty,
            CType::Int | CType::Float | CType::Bool | CType::Text | CType::Number | CType::Enum(_)
        )
    }

    fn order_code(&self, ty: CType, a: &str, b: &str) -> String {
        match ty {
            CType::Int | CType::Enum(_) => {
                format!("return ({a}) < ({b}) ? -1 : (({a}) > ({b}) ? 1 : 0);")
            }
            CType::Float => format!(
                "if (isnan({a}) || isnan({b})) return 0; return ({a}) < ({b}) ? -1 : (({a}) > ({b}) ? 1 : 0);"
            ),
            CType::Bool => {
                format!("return ({a}) == ({b}) ? 0 : (({a}) ? 1 : -1);")
            }
            CType::Text => format!(
                "if (m_text_lt(({a}), ({b}))) return -1;\n    if (m_text_lt(({b}), ({a}))) return 1;\n    return 0;"
            ),
            CType::Number => format!(
                "double x = ({a}).is_float ? ({a}).f : (double)({a}).i; double y = ({b}).is_float ? ({b}).f : (double)({b}).i; return x < y ? -1 : (x > y ? 1 : 0);"
            ),
            _ => "return 0;".into(),
        }
    }

    fn emit_list_helpers(&self, out: &mut String, ty: CType) {
        let Some((element, prefix, c_name, has_cap)) = self.list_info(ty) else {
            return;
        };
        let elem = self.c_type_name(element);
        let eq = self.eq_code(element, "a", "b");
        let native = if ty == CType::TextList {
            "list->native = NULL;"
        } else {
            ""
        };
        let cap = if has_cap {
            format!("list.cap = len;\n    ")
        } else {
            String::new()
        };
        let push = if has_cap {
            format!(
                "if (list->len == list->cap) {{\n        size_t cap = list->cap ? list->cap * 2 : 8;\n        {elem} *items = ({elem} *)realloc(list->items, cap * sizeof({elem}));\n        if (!items) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n        list->items = items;\n        list->cap = cap;\n    }}"
            )
        } else {
            format!(
                "{elem} *items = ({elem} *)realloc(list->items, (list->len + 1) * sizeof({elem}));\n    if (!items) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n    list->items = items;"
            )
        };
        let mut text = r#"static @C@ @P@_empty(void) {
    @C@ list = {0};
    return list;
}
static @C@ @P@_of(size_t len, @E@ *items) {
    @C@ list = @P@_empty();
    list.len = len;
    @CAP@if (len) {
        list.items = (@E@ *)malloc(len * sizeof(@E@));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        memcpy(list.items, items, len * sizeof(@E@));
    }
    return list;
}
static void @P@_push(@C@ *list, @E@ item) {
    @PUSH@
    list->items[list->len++] = item;
    @NATIVE@
}
static void @P@_clear(@C@ *list) {
    list->len = 0;
    @NATIVE@
}
static @E@ *@P@_at(@C@ *list, int64_t index) {
    if (index < 0 || (size_t)index >= list->len) m_panic(m_text("list index out of bounds"));
    return &list->items[index];
}
static @E@ @P@_get(@C@ list, int64_t index) {
    return *@P@_at(&list, index);
}
static void @P@_set(@C@ list, int64_t index, @E@ item) {
    *@P@_at(&list, index) = item;
}
static void @P@_insert(@C@ *list, int64_t index, @E@ item) {
    if (index < 0 || (size_t)index > list->len) m_panic(m_text("List.insert index is out of bounds"));
    @P@_push(list, item);
    size_t position = (size_t)index;
    for (size_t i = list->len - 1; i > position; i--) list->items[i] = list->items[i - 1];
    list->items[position] = item;
}
static bool @P@_take_at(@C@ *list, int64_t index, @E@ *out) {
    if (index < 0 || (size_t)index >= list->len) return false;
    *out = list->items[index];
    for (size_t i = (size_t)index; i + 1 < list->len; i++) list->items[i] = list->items[i + 1];
    list->len--;
    @NATIVE@
    return true;
}
static bool @P@_contains(@C@ list, @E@ needle) {
    for (size_t i = 0; i < list.len; i++) {
        @E@ a = list.items[i];
        @E@ b = needle;
        if (@EQ@) return true;
    }
    return false;
}
static int64_t @P@_index_of(@C@ list, @E@ needle) {
    for (size_t i = 0; i < list.len; i++) {
        @E@ a = list.items[i];
        @E@ b = needle;
        if (@EQ@) return (int64_t)i;
    }
    return -1;
}
static int64_t @P@_last_index_of(@C@ list, @E@ needle) {
    for (size_t i = list.len; i > 0; i--) {
        @E@ a = list.items[i - 1];
        @E@ b = needle;
        if (@EQ@) return (int64_t)(i - 1);
    }
    return -1;
}
static bool @P@_remove(@C@ *list, @E@ needle, bool *removed) {
    int64_t index = @P@_index_of(*list, needle);
    if (index < 0) return false;
    for (size_t i = (size_t)index; i + 1 < list->len; i++) list->items[i] = list->items[i + 1];
    list->len--;
    if (removed) *removed = true;
    @NATIVE@
    return true;
}
static bool @P@_eq(@C@ left, @C@ right) {
    if (left.len != right.len) return false;
    for (size_t i = 0; i < left.len; i++) {
        @E@ a = left.items[i];
        @E@ b = right.items[i];
        if (!(@EQ@)) return false;
    }
    return true;
}
static @C@ @P@_slice(@C@ list, size_t start, size_t count) {
    @C@ out = @P@_empty();
    for (size_t i = 0; i < count; i++) @P@_push(&out, list.items[start + i]);
    return out;
}
static @C@ @P@_reversed(@C@ list) {
    @C@ out = @P@_empty();
    for (size_t i = list.len; i > 0; i--) @P@_push(&out, list.items[i - 1]);
    return out;
}
static void @P@_reverse(@C@ *list) {
    for (size_t i = 0; i < list->len / 2; i++) {
        @E@ tmp = list->items[i];
        list->items[i] = list->items[list->len - 1 - i];
        list->items[list->len - 1 - i] = tmp;
    }
    @NATIVE@
}
static @C@ @P@_take(@C@ list, int64_t count) {
    if (count < 0) m_panic(m_text("List.take count must be non-negative"));
    size_t n = (size_t)count < list.len ? (size_t)count : list.len;
    return @P@_slice(list, 0, n);
}
static @C@ @P@_drop(@C@ list, int64_t count) {
    if (count < 0) m_panic(m_text("List.drop count must be non-negative"));
    size_t n = (size_t)count < list.len ? (size_t)count : list.len;
    return @P@_slice(list, n, list.len - n);
}
"#
        .replace("@C@", &c_name)
        .replace("@E@", &elem)
        .replace("@P@", &prefix)
        .replace("@EQ@", &eq)
        .replace("@NATIVE@", native)
        .replace("@CAP@", &cap)
        .replace("@PUSH@", &push);
        if self.orderable(element) {
            let order = self.order_code(element, "a", "b");
            let sort = r#"static int @P@_cmp(const void *pa, const void *pb) {
    @E@ a;
    @E@ b;
    memcpy(&a, pa, sizeof(a));
    memcpy(&b, pb, sizeof(b));
    @ORDER@
}
static void @P@_sort(@C@ *list) {
    if (list->len > 1) qsort(list->items, list->len, sizeof(@E@), @P@_cmp);
    @NATIVE@
}
static @C@ @P@_sorted(@C@ list) {
    @C@ out = @P@_slice(list, 0, list.len);
    @P@_sort(&out);
    return out;
}
"#
            .replace("@C@", &c_name)
            .replace("@E@", &elem)
            .replace("@P@", &prefix)
            .replace("@ORDER@", &order)
            .replace("@NATIVE@", native);
            text.push_str(&sort);
        }
        if self.format_supported(element) {
            if let Some(formatted) = self.format_expr(element, "list.items[i]") {
                let fmt = r#"static MStr *m_fmt_@P@(@C@ list) {
    MStr *out = m_text("[");
    for (size_t i = 0; i < list.len; i++) {
        if (i) out = m_concat(out, m_text(", "));
        out = m_concat(out, @ELEM@);
    }
    return m_concat(out, m_text("]"));
}
static MStr *@P@_join(@C@ list, MStr *separator) {
    MStr *out = m_text("");
    for (size_t i = 0; i < list.len; i++) {
        if (i) out = m_concat(out, separator);
        out = m_concat(out, @ELEM@);
    }
    return out;
}
"#
                .replace("@C@", &c_name)
                .replace("@P@", &prefix)
                .replace("@ELEM@", &formatted);
                text.push_str(&fmt);
            }
        }
        out.push_str(&text);
        out.push('\n');
    }

    fn emit_result_typedefs(&self, out: &mut String) {
        fn visit(
            this: &Codegen<'_>,
            id: usize,
            results: &[(CType, CType)],
            done: &mut [bool],
            out: &mut String,
        ) {
            if done[id] {
                return;
            }
            done[id] = true;
            let (ok, err) = results[id];
            if let CType::Result(dep) = ok {
                visit(this, dep, results, done, out);
            }
            if let CType::Result(dep) = err {
                visit(this, dep, results, done, out);
            }
            let ok_name = if ok == CType::Unit {
                "char".to_string()
            } else {
                this.c_type_name(ok)
            };
            let err_name = if err == CType::Unit {
                "char".to_string()
            } else {
                this.c_type_name(err)
            };
            out.push_str(&format!(
                "typedef struct mres_{id} {{ bool ok; {ok_name} ok_value; {err_name} err_value; }} mres_{id};\n"
            ));
        }
        let results = self.result_types.borrow().clone();
        let mut done = vec![false; results.len()];
        for id in 0..results.len() {
            visit(self, id, &results, &mut done, out);
        }
    }

    fn emit_type_helpers(&mut self, out: &mut String) {
        let option_count = self.option_types.borrow().len();
        let mut prototypes = String::new();
        for index in self.struct_emit_order() {
            if self.format_supported(CType::Struct(index)) {
                let c_name = &self.structs[index].c_name;
                prototypes.push_str(&format!("static MStr *m_fmt_struct_{c_name}({c_name});\n"));
            }
        }
        for index in 0..self.enums.len() {
            let c_name = &self.enums[index].c_name;
            if self.enums[index].is_payload {
                if self.format_supported(CType::PayloadEnum(index)) {
                    prototypes.push_str(&format!("static MStr *m_fmt_penum_{c_name}({c_name});\n"));
                }
            } else {
                prototypes.push_str(&format!("static MStr *m_fmt_enum_{c_name}({c_name});\n"));
            }
        }
        for id in 0..option_count {
            let inner = self.option_types.borrow()[id];
            if self.format_supported(inner) {
                prototypes.push_str(&format!("static MStr *m_fmt_opt_{id}(mopt_{id});\n"));
            }
        }
        let result_count = self.result_types.borrow().len();
        for id in 0..result_count {
            let (ok, err) = self.result_types.borrow()[id];
            if self.format_supported(ok) && self.format_supported(err) {
                prototypes.push_str(&format!("static MStr *m_fmt_res_{id}(mres_{id});\n"));
            }
        }
        let map_len0 = self.map_types.borrow().len();
        for id in 0..map_len0 {
            if self.format_supported(CType::Map(id)) {
                prototypes.push_str(&format!("static MStr *m_fmt_map_{id}(mmap_{id} *);\n"));
            }
        }
        let elem_len0 = self.elem_types.borrow().len();
        for id in 0..elem_len0 {
            let inner = self.elem_types.borrow()[id];
            if self.format_supported(inner) {
                if matches!(CType::Set(id), CType::Set(_)) {
                    prototypes.push_str(&format!("static MStr *m_fmt_set_{id}(mset_{id} *);\n"));
                    prototypes
                        .push_str(&format!("static MStr *m_fmt_queue_{id}(mqueue_{id} *);\n"));
                    prototypes
                        .push_str(&format!("static MStr *m_fmt_stack_{id}(mstack_{id} *);\n"));
                    prototypes
                        .push_str(&format!("static MStr *m_fmt_deque_{id}(mdeque_{id} *);\n"));
                }
                prototypes.push_str(&format!(
                    "static bool m_eq_set_{id}(mset_{id} *, mset_{id} *);\n"
                ));
            }
        }
        let mut list_kinds = vec![CType::TextList, CType::IntList];
        for index in self.struct_emit_order() {
            list_kinds.push(CType::StructList(index));
        }
        let general_lists = self.list_types.borrow().len();
        for id in 0..general_lists {
            list_kinds.push(CType::List(id));
        }
        for ty in &list_kinds {
            if let Some((element, prefix, c_name, _)) = self.list_info(*ty) {
                if self.format_supported(element) {
                    prototypes.push_str(&format!("static MStr *m_fmt_{prefix}({c_name});\n"));
                }
            }
        }
        if !prototypes.is_empty() {
            out.push_str(&prototypes);
            out.push('\n');
        }
        for id in 0..option_count {
            let inner = self.option_types.borrow()[id];
            let inner_name = self.c_type_name(inner);
            out.push_str(&format!(
                "static mopt_{id} m_opt_{id}_none(void) {{\n    mopt_{id} result;\n    result.present = false;\n    result.value = NULL;\n    return result;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static mopt_{id} m_opt_{id}_some({inner_name} value) {{\n    mopt_{id} result;\n    result.present = true;\n    result.value = ({inner_name} *)malloc(sizeof({inner_name}));\n    if (!result.value) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n    *result.value = value;\n    return result;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static {inner_name} m_opt_{id}_unwrap(mopt_{id} option) {{\n    if (!option.present || !option.value) m_panic(m_text(\"unwrap of None\"));\n    return *option.value;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static {inner_name} m_opt_{id}_or(mopt_{id} option, {inner_name} fallback) {{\n    if (option.present && option.value) return *option.value;\n    return fallback;\n}}\n\n"
            ));
            if self.format_supported(inner) {
                if let Some(formatted) = self.format_expr(inner, "*option.value") {
                    out.push_str(&format!(
                        "static MStr *m_fmt_opt_{id}(mopt_{id} option) {{\n    if (!option.present || !option.value) return m_text(\"Option.None\");\n    return m_concat(m_text(\"Some(\"), m_concat({formatted}, m_text(\")\")));\n}}\n\n"
                    ));
                }
            }
        }
        for id in 0..result_count {
            let (ok, err) = self.result_types.borrow()[id];
            let ok_name = if ok == CType::Unit {
                "char".to_string()
            } else {
                self.c_type_name(ok)
            };
            let err_name = if err == CType::Unit {
                "char".to_string()
            } else {
                self.c_type_name(err)
            };
            out.push_str(&format!(
                "static mres_{id} m_res_{id}_ok({ok_name} value) {{\n    mres_{id} result;\n    result.ok = true;\n    result.ok_value = value;\n    memset(&result.err_value, 0, sizeof(result.err_value));\n    return result;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static mres_{id} m_res_{id}_err({err_name} value) {{\n    mres_{id} result;\n    result.ok = false;\n    result.err_value = value;\n    memset(&result.ok_value, 0, sizeof(result.ok_value));\n    return result;\n}}\n\n"
            ));
            if self.format_supported(ok) && self.format_supported(err) {
                let ok_fmt = self
                    .format_expr(ok, "value.ok_value")
                    .unwrap_or_else(|| "m_text(\"\")".into());
                let err_fmt = self
                    .format_expr(err, "value.err_value")
                    .unwrap_or_else(|| "m_text(\"\")".into());
                out.push_str(&format!(
                    "static MStr *m_fmt_res_{id}(mres_{id} value) {{\n    if (value.ok) return m_concat(m_text(\"Ok(\"), m_concat({ok_fmt}, m_text(\")\")));\n    return m_concat(m_text(\"Err(\"), m_concat({err_fmt}, m_text(\")\")));\n}}\n\n"
                ));
            }
        }
        for ty in &list_kinds {
            self.emit_list_helpers(out, *ty);
        }
        for index in self.struct_emit_order() {
            if !self.format_supported(CType::Struct(index)) {
                continue;
            }
            let def = &self.structs[index];
            let c_name = def.c_name.clone();
            let name = def.name.clone();
            let tuple_like = def.tuple_like;
            let mut body = if tuple_like {
                format!("static MStr *m_fmt_struct_{c_name}({c_name} value) {{\n    MStr *out = m_text(\"[\");\n")
            } else {
                format!(
                    "static MStr *m_fmt_struct_{c_name}({c_name} value) {{\n    MStr *out = m_text(\"{name} {{ \");\n"
                )
            };
            let fields = def.fields.clone();
            for (position, (field, field_ty)) in fields.iter().enumerate() {
                let Some(formatted) = self.format_expr(*field_ty, &format!("value.{field}")) else {
                    continue;
                };
                if tuple_like {
                    body.push_str(&format!("    out = m_concat(out, {formatted});\n"));
                } else {
                    body.push_str(&format!(
                        "    out = m_concat(out, m_text(\"{field}: \"));\n    out = m_concat(out, {formatted});\n"
                    ));
                }
                if position + 1 < fields.len() {
                    body.push_str("    out = m_concat(out, m_text(\", \"));\n");
                }
            }
            if tuple_like {
                body.push_str("    return m_concat(out, m_text(\"]\"));\n}\n\n");
            } else {
                body.push_str("    return m_concat(out, m_text(\" }\"));\n}\n\n");
            }
            out.push_str(&body);
        }
        for index in 0..self.enums.len() {
            let def = &self.enums[index];
            let c_name = def.c_name.clone();
            let name = def.name.clone();
            if def.is_payload {
                let mut body = format!("static MStr *m_fmt_penum_{c_name}({c_name} value) {{\n    switch (value.tag) {{\n");
                let mut variants: Vec<(&String, &i64)> = def.variants.iter().collect();
                variants.sort_by_key(|(_, tag)| **tag);
                for (variant, _) in variants {
                    let Some(tag) = self.enum_tag_name(index, variant) else {
                        continue;
                    };
                    let fields = def.variant_fields.get(variant).cloned().unwrap_or_default();
                    if fields.is_empty() {
                        body.push_str(&format!(
                            "        case {tag}: return m_text(\"{name}.{variant}\");\n"
                        ));
                    } else {
                        let mut piece = format!("m_text(\"{variant}(\")");
                        for (position, (field_name, field_ty)) in fields.iter().enumerate() {
                            if position > 0 {
                                piece = format!("m_concat({piece}, m_text(\", \"))");
                            }
                            let mut access = format!(
                                "value.u.v_{}.f_{}",
                                sanitize(variant),
                                sanitize(field_name)
                            );
                            if Self::enum_field_is_boxed(index, *field_ty) {
                                access = format!("(*{access})");
                            }
                            let formatted = self
                                .format_expr(*field_ty, &access)
                                .unwrap_or_else(|| "m_text(\"\")".into());
                            piece = format!("m_concat({piece}, {formatted})");
                        }
                        piece = format!("m_concat({piece}, m_text(\")\"))");
                        body.push_str(&format!("        case {tag}: return {piece};\n"));
                    }
                }
                body.push_str("        default: return m_text(\"?\");\n    }\n}\n\n");
                out.push_str(&body);
            } else {
                let mut body = format!(
                    "static MStr *m_fmt_enum_{c_name}({c_name} value) {{\n    switch (value) {{\n"
                );
                let mut variants: Vec<(&String, &i64)> = def.variants.iter().collect();
                variants.sort_by_key(|(_, tag)| **tag);
                for (variant, _) in variants {
                    body.push_str(&format!(
                        "        case {c_name}_{}: return m_text(\"{name}.{variant}\");\n",
                        sanitize(variant)
                    ));
                }
                body.push_str("        default: return m_text(\"?\");\n    }\n}\n\n");
                out.push_str(&body);
            }
        }
        for id in 0..map_len0 {
            let (key_ty, value_ty) = self.map_types.borrow()[id];
            let key_c = self.c_type_name(key_ty);
            let value_c = self.c_type_name(value_ty);
            let Some(kfmt) = self.format_expr(key_ty, "k") else {
                continue;
            };
            let Some(vfmt) = self.format_expr(value_ty, "v") else {
                continue;
            };
            out.push_str(&format!(
                "static MStr *m_fmt_map_{id}(mmap_{id} *map) {{\n    MStr *out = m_text(\"{{\");\n    if (map) for (size_t i = 0; i < map->len; i++) {{\n        if (i) out = m_concat(out, m_text(\", \"));\n        {key_c} k = *({key_c} const *)m_rt_map_key_at(map, i);\n        {value_c} v = *({value_c} const *)m_rt_map_value_at(map, i);\n        out = m_concat(out, {kfmt});\n        out = m_concat(out, m_text(\": \"));\n        out = m_concat(out, {vfmt});\n    }}\n    return m_concat(out, m_text(\"}}\"));\n}}\n\n"
            ));
        }
        for id in 0..elem_len0 {
            let inner = self.elem_types.borrow()[id];
            let inner_c = self.c_type_name(inner);
            let hash = self.hash_helper(inner).unwrap_or_else(|_| "NULL".into());
            let eq = self.eq_helper(inner).unwrap_or_else(|_| "NULL".into());
            out.push_str(&format!(
                "static bool m_eq_set_{id}(mset_{id} *a, mset_{id} *b) {{\n    if (a == b) return true;\n    if (!a || !b || a->len != b->len) return false;\n    for (size_t i = 0; i < a->len; i++) {{\n        const void *item = m_rt_set_item_at(a, i);\n        if (m_rt_set_find(b, item) == SIZE_MAX) return false;\n    }}\n    return true;\n}}\n"
            ));
            let _ = (hash, eq);
            if let Some(fmt) = self.format_expr(inner, "item") {
                out.push_str(&format!(
                    "static MStr *m_fmt_set_{id}(mset_{id} *set) {{\n    MStr *out = m_text(\"{{\");\n    if (set) for (size_t i = 0; i < set->len; i++) {{\n        if (i) out = m_concat(out, m_text(\", \"));\n        {inner_c} item = *({inner_c} const *)m_rt_set_item_at(set, i);\n        out = m_concat(out, {fmt});\n    }}\n    return m_concat(out, m_text(\"}}\"));\n}}\n"
                ));
                for (kind, label, tyname) in [
                    ("queue", "Queue", "mqueue"),
                    ("stack", "Stack", "mstack"),
                    ("deque", "Deque", "mdeque"),
                ] {
                    out.push_str(&format!(
                        "static MStr *m_fmt_{kind}_{id}({tyname}_{id} *deque) {{\n    MStr *out = m_text(\"{label}[\");\n    if (deque) for (size_t i = 0; i < deque->len; i++) {{\n        if (i) out = m_concat(out, m_text(\", \"));\n        {inner_c} item = *({inner_c} const *)m_rt_deque_at(deque, i);\n        out = m_concat(out, {fmt});\n    }}\n    return m_concat(out, m_text(\"]\"));\n}}\n\n"
                    ));
                }
            }
        }
        self.emit_error_codecs(out);
        self.emit_error_converters(out);
    }

    fn value_pack_code(&self, ty: CType, expr: &str) -> String {
        match ty {
            CType::Int => format!("m_rt_value_int((int64_t)({expr}))"),
            CType::Float => format!("m_rt_value_float((double)({expr}))"),
            CType::Bool => format!("m_rt_value_bool((bool)({expr}))"),
            CType::Text => format!("m_rt_value_text({expr})"),
            CType::Enum(_) => format!("m_rt_value_enum((int64_t)({expr}))"),
            CType::PayloadEnum(index) => format!(
                "m_rt_value_error(m_pack_{}({expr}))",
                self.enums[index].c_name
            ),
            _ => "m_rt_value_int(0)".to_string(),
        }
    }

    fn value_unpack_expr(&self, ty: CType, expr: &str) -> String {
        match ty {
            CType::Int => format!("m_rt_value_as_int({expr})"),
            CType::Float => format!("m_rt_value_as_float({expr})"),
            CType::Bool => format!("m_rt_value_as_bool({expr})"),
            CType::Text => format!("m_rt_value_as_text({expr})"),
            CType::Enum(index) => {
                format!("(({})m_rt_value_as_int({expr}))", self.enums[index].c_name)
            }
            CType::PayloadEnum(index) => format!(
                "m_unpack_{}(m_rt_value_as_error({expr}))",
                self.enums[index].c_name
            ),
            _ => format!("(({}){{0}})", self.c_type_name(ty)),
        }
    }

    fn emit_error_codecs(&self, out: &mut String) {
        for index in 0..self.enums.len() {
            let def = self.enums[index].clone();
            if def.name.is_empty() {
                continue;
            }
            let c_name = def.c_name.clone();
            let mut body = format!("static MRtError *m_pack_{c_name}({c_name} value);\nstatic {c_name} m_unpack_{c_name}(MRtError *error);\n");
            let mut variants: Vec<(&String, &i64)> = def.variants.iter().collect();
            variants.sort_by_key(|(_, tag)| **tag);
            if def.is_payload {
                body.push_str(&format!("static MRtError *m_pack_{c_name}({c_name} value) {{\n    switch (value.tag) {{\n"));
                for (variant, _) in &variants {
                    let Some(tag) = self.enum_tag_name(index, variant) else {
                        continue;
                    };
                    let fields = def
                        .variant_fields
                        .get(*variant)
                        .cloned()
                        .unwrap_or_default();
                    if fields.is_empty() {
                        body.push_str(&format!("        case {tag}: return m_rt_error_new(m_text(\"{}\"), m_text(\"{}\"), {tag}, 0);\n", def.name, variant));
                    } else {
                        body.push_str(&format!("        case {tag}: {{\n            MRtError *error = m_rt_error_new(m_text(\"{}\"), m_text(\"{}\"), {tag}, {});\n", def.name, variant, fields.len()));
                        for (fi, (field_name, field_ty)) in fields.iter().enumerate() {
                            let mut access = format!(
                                "value.u.v_{}.f_{}",
                                sanitize(variant),
                                sanitize(field_name)
                            );
                            if Self::enum_field_is_boxed(index, *field_ty) {
                                access = format!("(*{access})");
                            }
                            body.push_str(&format!(
                                "            error->values[{fi}] = {};\n",
                                self.value_pack_code(*field_ty, &access)
                            ));
                        }
                        body.push_str("            return error;\n        }\n");
                    }
                }
                body.push_str(&format!("        default: return m_rt_error_new(m_text(\"{}\"), m_text(\"Unknown\"), 0, 0);\n    }}\n}}\n", def.name));
                body.push_str(&format!("static {c_name} m_unpack_{c_name}(MRtError *error) {{\n    {c_name} out;\n    memset(&out, 0, sizeof(out));\n    if (!error) return out;\n    out.tag = error->tag;\n    switch (error->tag) {{\n"));
                for (variant, _) in &variants {
                    let Some(tag) = self.enum_tag_name(index, variant) else {
                        continue;
                    };
                    let fields = def
                        .variant_fields
                        .get(*variant)
                        .cloned()
                        .unwrap_or_default();
                    if fields.is_empty() {
                        body.push_str(&format!("        case {tag}: break;\n"));
                        continue;
                    }
                    body.push_str(&format!("        case {tag}: {{\n"));
                    for (fi, (field_name, field_ty)) in fields.iter().enumerate() {
                        let access =
                            format!("out.u.v_{}.f_{}", sanitize(variant), sanitize(field_name));
                        let value_expr =
                            self.value_unpack_expr(*field_ty, &format!("error->values[{fi}]"));
                        if Self::enum_field_is_boxed(index, *field_ty) {
                            body.push_str(&format!("            {{ {c_name} tmp = {value_expr}; {c_name} *boxed = malloc(sizeof *boxed); if (!boxed) abort(); *boxed = tmp; {access} = boxed; }}\n"));
                        } else {
                            body.push_str(&format!("            {access} = {value_expr};\n"));
                        }
                    }
                    body.push_str("            break;\n        }\n");
                }
                body.push_str("        default: break;\n    }\n    return out;\n}\n\n");
            } else {
                body.push_str(&format!(
                    "static MRtError *m_pack_{c_name}({c_name} value) {{\n    switch (value) {{\n"
                ));
                for (variant, tag) in &variants {
                    body.push_str(&format!("        case {c_name}_{}: return m_rt_error_new(m_text(\"{}\"), m_text(\"{}\"), {tag}, 0);\n", sanitize(variant), def.name, variant));
                }
                body.push_str(&format!("        default: return m_rt_error_new(m_text(\"{}\"), m_text(\"Unknown\"), 0, 0);\n    }}\n}}\n", def.name));
                body.push_str(&format!("static {c_name} m_unpack_{c_name}(MRtError *error) {{\n    if (!error) return ({c_name})0;\n    switch (error->tag) {{\n"));
                for (variant, tag) in &variants {
                    body.push_str(&format!(
                        "        case {tag}: return {c_name}_{};\n",
                        sanitize(variant)
                    ));
                }
                body.push_str(&format!(
                    "        default: return ({c_name})0;\n    }}\n}}\n\n"
                ));
            }
            out.push_str(&body);
        }
    }

    fn emit_error_converters(&self, out: &mut String) {
        if let Some(index) = self.main_enums.get("IOError").copied() {
            let c_name = self.enums[index].c_name.clone();
            let not_found = self
                .enum_tag_name(index, "NotFound")
                .unwrap_or_else(|| "0".into());
            let denied = self
                .enum_tag_name(index, "Denied")
                .unwrap_or_else(|| "1".into());
            let other = self
                .enum_tag_name(index, "Other")
                .unwrap_or_else(|| "2".into());
            let field = format!("out.u.v_{}.f_message", sanitize("Other"));
            out.push_str(&format!("static {c_name} m_rt_gen_io_error(MRtIoError error) {{\n    {c_name} out; memset(&out, 0, sizeof(out));\n    switch (error.kind) {{\n        case MR_RT_IO_NOT_FOUND: out.tag = {not_found}; break;\n        case MR_RT_IO_DENIED: out.tag = {denied}; break;\n        default: out.tag = {other}; {field} = error.message ? error.message : m_text(\"I/O error\"); break;\n    }}\n    return out;\n}}\n"));
        }
        if let Some(index) = self.main_enums.get("ParseError").copied() {
            let c_name = self.enums[index].c_name.clone();
            let tag = self
                .enum_tag_name(index, "Invalid")
                .unwrap_or_else(|| "0".into());
            let field = format!("out.u.v_{}.f_message", sanitize("Invalid"));
            out.push_str(&format!("static {c_name} m_rt_gen_parse_error(MStr *message) {{\n    {c_name} out; memset(&out, 0, sizeof(out));\n    out.tag = {tag}; {field} = message ? message : m_text(\"parse error\");\n    return out;\n}}\n"));
        }
        if let Some(index) = self.main_enums.get("JsonError").copied() {
            let c_name = self.enums[index].c_name.clone();
            let tag = self
                .enum_tag_name(index, "InvalidSyntax")
                .unwrap_or_else(|| "0".into());
            let field = format!("out.u.v_{}.f_message", sanitize("InvalidSyntax"));
            out.push_str(&format!("static {c_name} m_rt_gen_json_error(MStr *message) {{\n    {c_name} out; memset(&out, 0, sizeof(out));\n    out.tag = {tag}; {field} = message ? message : m_text(\"JSON error\");\n    return out;\n}}\n"));
        }
        out.push('\n');
    }

    fn raise_statement(&self, error_ty: CType, value: &str) -> String {
        match error_ty {
            CType::Enum(index) | CType::PayloadEnum(index) => {
                format!("m_rt_raise(m_pack_{}({value}));", self.enums[index].c_name)
            }
            CType::Text => format!("m_rt_raise(m_rt_error_text({value}));"),
            _ => "m_rt_raise(m_rt_error_text(m_text(\"error\")));".to_string(),
        }
    }

    fn unpack_error_expr(&self, error_ty: CType, error: &str) -> String {
        match error_ty {
            CType::Enum(index) | CType::PayloadEnum(index) => {
                format!("m_unpack_{}({error})", self.enums[index].c_name)
            }
            CType::Text => format!("m_rt_error_to_text({error})"),
            _ => "0".to_string(),
        }
    }

    fn method_throws(&self, receiver: CType, name: &str) -> Option<CType> {
        if let CType::Struct(index) = receiver {
            if let Some(signature) = self.methods.get(&(index, name.to_string())) {
                return signature.throws;
            }
        }
        if let CType::Enum(index) | CType::PayloadEnum(index) = receiver {
            if let Some(signature) = self.enum_methods.get(&(index, name.to_string())) {
                return signature.throws;
            }
        }
        None
    }

    fn infer_throw_type(&self, expr: &Expr) -> Option<CType> {
        if let Ok(ty) = self.ty(expr) {
            if let CType::Result(id) = ty {
                return Some(self.result_types.borrow()[id].1);
            }
        }
        match &expr.kind {
            ExprKind::Call { callee, .. } => {
                let path = callee_path(callee)?;
                self.resolve_function(&path).and_then(|sig| sig.throws)
            }
            ExprKind::MethodCall { receiver, name, .. } => {
                let receiver_ty = self.ty(receiver).ok()?;
                self.method_throws(receiver_ty, name)
            }
            ExprKind::Try(inner) => {
                if let Ok(CType::Result(id)) = self.ty(inner) {
                    return Some(self.result_types.borrow()[id].1);
                }
                self.infer_throw_type(inner)
            }
            ExprKind::Throw(value) => Some(self.ty(value).unwrap_or(CType::Text)),
            ExprKind::Binary {
                op: BinOp::Coalesce,
                left,
                right,
            } => {
                if let Ok(CType::Result(id)) = self.ty(left) {
                    return Some(self.result_types.borrow()[id].1);
                }
                self.infer_throw_type(right)
            }
            ExprKind::Binary { left, right, .. } => self
                .infer_throw_type(left)
                .or_else(|| self.infer_throw_type(right)),
            ExprKind::Block(block) => {
                if let Some(tail) = &block.tail {
                    if let Some(found) = self.infer_throw_type(tail) {
                        return Some(found);
                    }
                }
                for statement in block.statements.iter().rev() {
                    if let StmtKind::Throw(value) = &statement.kind {
                        return Some(self.ty(value).unwrap_or(CType::Text));
                    }
                    if let StmtKind::Expr(inner) = &statement.kind {
                        if let Some(found) = self.infer_throw_type(inner) {
                            return Some(found);
                        }
                    }
                }
                None
            }
            ExprKind::Match { scrutinee, arms } => {
                if let Some(found) = self.infer_throw_type(scrutinee) {
                    return Some(found);
                }
                arms.iter().find_map(|arm| self.infer_throw_type(&arm.body))
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self
                .infer_throw_type(cond)
                .or_else(|| {
                    self.infer_throw_type(&Expr::new(
                        ExprKind::Block((*then_block).clone()),
                        then_block.span,
                    ))
                })
                .or_else(|| {
                    else_branch
                        .as_ref()
                        .and_then(|branch| self.infer_throw_type(branch))
                }),
            ExprKind::Catch { .. } => None,
            _ => None,
        }
    }

    fn struct_emit_order(&self) -> Vec<usize> {
        fn visit(index: usize, structs: &[StructDef], state: &mut [u8], order: &mut Vec<usize>) {
            if state[index] != 0 {
                return;
            }
            state[index] = 1;
            for (_, ty) in &structs[index].fields {
                if let CType::Struct(dep) = ty {
                    visit(*dep, structs, state, order);
                }
            }
            state[index] = 2;
            order.push(index);
        }
        let mut state = vec![0u8; self.structs.len()];
        let mut order = Vec::new();
        for index in 0..self.structs.len() {
            if self.structs[index].valid {
                visit(index, &self.structs, &mut state, &mut order);
            }
        }
        order
    }

    fn c_param_type(&self, params: &[CType], mut_self: bool, index: usize) -> String {
        if index == 0 && mut_self {
            format!("{} *", self.c_type_name(params[0]))
        } else {
            self.c_type_name(params[index])
        }
    }

    fn prototype(&self, signature: &FnSig) -> String {
        let params = if signature.params.is_empty() {
            "void".to_string()
        } else {
            signature
                .params
                .iter()
                .enumerate()
                .map(|(index, _)| self.c_param_type(&signature.params, signature.mut_self, index))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "static {} {}({params});",
            self.c_type_name(signature.ret),
            signature.c_name
        )
    }

    fn c_type_name(&self, ty: CType) -> String {
        match ty {
            CType::Int => "int64_t".into(),
            CType::Float => "double".into(),
            CType::Bool => "bool".into(),
            CType::Text => "MStr *".into(),
            CType::TextList => "MStrList".into(),
            CType::IntList => "MIntList".into(),
            CType::Unit => "void".into(),
            CType::Struct(index) => self.structs[index].c_name.clone(),
            CType::Function(_) => "MClosure".into(),
            CType::Number => "MNum".into(),
            CType::Pointer => "void *".into(),
            CType::Option(index) => format!("mopt_{index}"),
            CType::Result(index) => format!("mres_{index}"),
            CType::StructList(index) => format!("mlist_{}", self.structs[index].c_name),
            CType::Enum(index) | CType::PayloadEnum(index) => self.enums[index].c_name.clone(),
            CType::List(index) => format!("mlist_{index}"),
            CType::Duration => "int64_t".into(),
            CType::Ext(ExtType::AtomicInt) => "MRtAtomic *".into(),
            CType::Ext(ExtType::TaskQueue) => "MRtClosureQueue *".into(),
            CType::Ext(ExtType::Channel(_)) => "MRtIntChannel *".into(),
            CType::Ext(ExtType::Mutex(_)) => "MRtIntMutex *".into(),
            CType::Ext(ExtType::Image) => "MRtImage *".into(),
            CType::Ext(ExtType::Database) => "MRtDatabase *".into(),
            CType::Ext(_) => "void *".into(),
            CType::DateTime => "MDateTime".into(),
            CType::Json => "MJson *".into(),
            CType::Regex => "MRx *".into(),
            CType::File => "MRFile *".into(),
            CType::TextBuilder => "MRtTextBuilder *".into(),
            CType::ArgParser => "MRtCliParser *".into(),
            CType::ParsedArgs => "MRtCliParsed *".into(),
            CType::Range => "MRange".into(),
            CType::Capability(_) => "int".into(),
            CType::Map(index) => format!("mmap_{index} *"),
            CType::Set(index) => format!("mset_{index} *"),
            CType::Queue(index) => format!("mqueue_{index} *"),
            CType::Stack(index) => format!("mstack_{index} *"),
            CType::Deque(index) => format!("mdeque_{index} *"),
            CType::Iterator(index) => format!("miter_{index} *"),
        }
    }

    fn list_type(&self, element: CType) -> usize {
        let mut types = self.list_types.borrow_mut();
        if let Some(index) = types.iter().position(|ty| *ty == element) {
            return index;
        }
        types.push(element);
        types.len() - 1
    }

    fn intern_list(&self, element: CType) -> CType {
        match element {
            CType::Text => CType::TextList,
            CType::Int => CType::IntList,
            CType::Struct(index) => CType::StructList(index),
            other => CType::List(self.list_type(other)),
        }
    }

    /// Returns `(element type, helper prefix, C struct name, has capacity field)`.
    fn list_info(&self, ty: CType) -> Option<(CType, String, String, bool)> {
        match ty {
            CType::TextList => Some((CType::Text, "m_ltext".into(), "MStrList".into(), false)),
            CType::IntList => Some((CType::Int, "m_lint".into(), "MIntList".into(), false)),
            CType::StructList(index) => Some((
                CType::Struct(index),
                format!("m_lstruct_{}", self.structs[index].c_name),
                format!("mlist_{}", self.structs[index].c_name),
                true,
            )),
            CType::List(index) => {
                let element = *self.list_types.borrow().get(index)?;
                Some((
                    element,
                    format!("m_list_{index}"),
                    format!("mlist_{index}"),
                    true,
                ))
            }
            _ => None,
        }
    }

    fn intern_map(&self, key: CType, value: CType) -> usize {
        let mut types = self.map_types.borrow_mut();
        if let Some(index) = types.iter().position(|pair| *pair == (key, value)) {
            return index;
        }
        types.push((key, value));
        types.len() - 1
    }

    fn intern_elem(&self, ty: CType) -> usize {
        let mut types = self.elem_types.borrow_mut();
        if let Some(index) = types.iter().position(|item| *item == ty) {
            return index;
        }
        types.push(ty);
        types.len() - 1
    }

    fn find_tuple_struct(&self, elements: &[CType]) -> Option<usize> {
        self.structs.iter().position(|def| {
            def.valid
                && def.tuple_like
                && def.fields.len() == elements.len()
                && def
                    .fields
                    .iter()
                    .zip(elements)
                    .all(|((_, field_ty), wanted)| field_ty == wanted)
        })
    }

    fn result_type(&self, ok: CType, err: CType) -> usize {
        let mut types = self.result_types.borrow_mut();
        if let Some(index) = types.iter().position(|pair| *pair == (ok, err)) {
            return index;
        }
        types.push((ok, err));
        types.len() - 1
    }

    fn error_ctype(&self, errors: &std::collections::BTreeSet<String>) -> CType {
        if errors.len() == 1 {
            let name = errors.iter().next().cloned().unwrap_or_default();
            let path = vec![name];
            if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                return self.enum_ctype(index);
            }
            if let Some(index) = self.resolve_enum_in(None, &path) {
                return self.enum_ctype(index);
            }
        }
        CType::Text
    }

    fn hash_helper(&mut self, ty: CType) -> Cg<String> {
        let key = format!("h:{}", self.c_type_name(ty));
        if let Some(helper) = self.hash_helpers.get(&key) {
            return Ok(helper.clone());
        }
        let c_ty = self.c_type_name(ty);
        let body = match ty {
            CType::Int | CType::Float | CType::Bool | CType::Enum(_) | CType::Duration | CType::Pointer => {
                if ty == CType::Float {
                    "    double v = *(const double *)key; uint64_t bits = 0; memcpy(&bits, &v, sizeof(bits)); bits ^= bits >> 33; bits *= UINT64_C(0xff51afd7ed558ccd); bits ^= bits >> 33; return (size_t)bits;".to_string()
                } else if ty == CType::Int || ty == CType::Duration {
                    "    uint64_t bits = (uint64_t)*(const int64_t *)key; bits ^= bits >> 33; bits *= UINT64_C(0xff51afd7ed558ccd); bits ^= bits >> 33; return (size_t)bits;".to_string()
                } else {
                    format!("    {c_ty} v = *({c_ty} const *)key; uint64_t bits = (uint64_t)v; bits ^= bits >> 33; bits *= UINT64_C(0xff51afd7ed558ccd); bits ^= bits >> 33; return (size_t)bits;")
                }
            }
            CType::Text => "    MStr *s = *(MStr **)key; uint64_t h = UINT64_C(1469598103934665603); for (size_t i = 0; i < s->len; i++) { h ^= (unsigned char)s->data[i]; h *= UINT64_C(1099511628211); } return (size_t)h;".to_string(),
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let mut lines = format!("    {c_ty} v = *({c_ty} const *)key; uint64_t h = UINT64_C(1469598103934665603);\n");
                for (name, field_ty) in &fields {
                    let helper = self.hash_helper(*field_ty)?;
                    let field = c_field_name(name);
                    lines.push_str(&format!("    h ^= (uint64_t){helper}(&v.{field}) + UINT64_C(0x9e3779b97f4a7c15) + (h << 6) + (h >> 2);\n"));
                }
                lines.push_str("    return (size_t)h;");
                lines
            }
            CType::PayloadEnum(_) => "    (void)key; return 0;".to_string(),
            CType::Number => "    MNum v = *(const MNum *)key; uint64_t bits = v.is_float ? (uint64_t)v.f : (uint64_t)v.i; return (size_t)(bits ^ (bits >> 33));".to_string(),
            _ => return Err(self.unsupported("this map key type", Span::new(0, 0))),
        };
        let helper = self.add_helper(format!(
            "static size_t @H@(const void *key) {{\n{body}\n}}\n"
        ));
        self.hash_helpers.insert(key, helper.clone());
        Ok(helper)
    }

    fn eq_helper(&mut self, ty: CType) -> Cg<String> {
        let key = format!("e:{}", self.c_type_name(ty));
        if let Some(helper) = self.eq_helpers.get(&key) {
            return Ok(helper.clone());
        }
        let c_ty = self.c_type_name(ty);
        let expr = match ty {
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let mut checks = Vec::new();
                for (name, field_ty) in &fields {
                    let field = c_field_name(name);
                    checks.push(self.eq_code(
                        *field_ty,
                        &format!("a.{field}"),
                        &format!("b.{field}"),
                    ));
                }
                if checks.is_empty() {
                    "true".into()
                } else {
                    checks.join(" && ")
                }
            }
            CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_) => {
                let (_, prefix, _, _) = self.list_info(ty).unwrap();
                format!("{prefix}_eq(a, b)")
            }
            _ => self.eq_code(ty, "a", "b"),
        };
        let helper = self.add_helper(format!("static bool @H@(const void *left, const void *right) {{\n    {c_ty} a = *({c_ty} const *)left; {c_ty} b = *({c_ty} const *)right;\n    return {expr};\n}}\n"));
        self.eq_helpers.insert(key, helper.clone());
        Ok(helper)
    }

    fn map_ctor_helper(&mut self, id: usize) -> Cg<String> {
        let (key, value) = self.map_types.borrow()[id];
        let key_c = self.c_type_name(key);
        let value_c = self.c_type_name(value);
        let hash = self.hash_helper(key)?;
        let eq = self.eq_helper(key)?;
        let helper = self.add_helper(format!("static mmap_{id} *@H@(void) {{\n    return (mmap_{id} *)m_rt_map_new(sizeof({key_c}), sizeof({value_c}), {hash}, {eq});\n}}\n"));
        Ok(helper)
    }

    fn map_set_helper(&mut self, id: usize) -> Cg<String> {
        let (key, value) = self.map_types.borrow()[id];
        let key_c = self.c_type_name(key);
        let value_c = self.c_type_name(value);
        let helper = self.add_helper(format!("static void @H@(mmap_{id} *map, {key_c} key, {value_c} value) {{\n    m_rt_map_set(map, &key, &value);\n}}\n"));
        Ok(helper)
    }

    fn map_get_helper(&mut self, id: usize) -> Cg<String> {
        self.map_lookup_helper(id)
    }

    fn map_lookup_helper(&mut self, id: usize) -> Cg<String> {
        let (key, value) = self.map_types.borrow()[id];
        let key_c = self.c_type_name(key);
        let value_c = self.c_type_name(value);
        let opt = self.option_type(value);
        let helper = self.add_helper(format!("static mopt_{opt} @H@(const mmap_{id} *map, {key_c} key) {{\n    {value_c} out; memset(&out, 0, sizeof(out));\n    if (m_rt_map_get(map, &key, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
        Ok(helper)
    }

    fn intern_fn_type(&self, params: Vec<CType>, ret: CType) -> usize {
        let mut types = self.fn_types.borrow_mut();
        if let Some(index) = types
            .iter()
            .position(|function| function.params == params && function.ret == ret)
        {
            return index;
        }
        types.push(FnType { params, ret });
        types.len() - 1
    }

    fn fn_type(&self, index: usize) -> FnType {
        self.fn_types.borrow()[index].clone()
    }

    fn c_type_from_ty(&self, ty: &Ty, span: Span) -> Cg<CType> {
        match ty {
            Ty::Int => Ok(CType::Int),
            Ty::Float => Ok(CType::Float),
            Ty::Bool => Ok(CType::Bool),
            Ty::Text => Ok(CType::Text),
            Ty::Number => Ok(CType::Number),
            Ty::Unit => Ok(CType::Unit),
            Ty::Option(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Option(self.option_type(inner)))
            }
            Ty::List(inner) => {
                let element = self.c_type_from_ty(inner, span)?;
                Ok(self.intern_list(element))
            }
            Ty::Array(inner, _) => {
                let element = self.c_type_from_ty(inner, span)?;
                Ok(self.intern_list(element))
            }
            Ty::Named(name) => {
                let path: Vec<String> = name.split('.').map(str::to_string).collect();
                if let Some(index) = self.resolve_struct_in(self.current_module, &path) {
                    Ok(CType::Struct(index))
                } else if let Some(ty) = self.resolve_alias_in(self.current_module, &path) {
                    Ok(ty)
                } else if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                    Ok(self.enum_ctype(index))
                } else {
                    Err(self.unsupported("this value type in the native backend", span))
                }
            }
            Ty::Record(fields) => {
                let key = record_key(fields);
                if let Some(index) = self.record_structs.get(&key) {
                    Ok(CType::Struct(*index))
                } else {
                    Err(self.unsupported("this record type in the native backend", span))
                }
            }
            Ty::Tuple(elements) => {
                let key = tuple_key(elements);
                if let Some(index) = self.tuple_structs.get(&key) {
                    Ok(CType::Struct(*index))
                } else {
                    Err(self.unsupported("this tuple type in the native backend", span))
                }
            }
            Ty::Char => Ok(CType::Int),
            Ty::Bytes => Ok(CType::IntList),
            Ty::Range => Ok(CType::Range),
            Ty::Json => Ok(CType::Json),
            Ty::Regex => Ok(CType::Regex),
            Ty::File => Ok(CType::File),
            Ty::TextBuilder => Ok(CType::TextBuilder),
            Ty::ArgParser => Ok(CType::ArgParser),
            Ty::ParsedArgs => Ok(CType::ParsedArgs),
            Ty::Duration => Ok(CType::Duration),
            Ty::AtomicInt => Ok(CType::Ext(ExtType::AtomicInt)),
            Ty::TaskQueue => Ok(CType::Ext(ExtType::TaskQueue)),
            Ty::Channel(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Ext(ExtType::Channel(self.intern_elem(inner))))
            }
            Ty::Mutex(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Ext(ExtType::Mutex(self.intern_elem(inner))))
            }
            Ty::Image => Ok(CType::Ext(ExtType::Image)),
            Ty::Database => Ok(CType::Ext(ExtType::Database)),
            Ty::TcpStream => Ok(CType::Ext(ExtType::TcpStream)),
            Ty::TcpListener => Ok(CType::Ext(ExtType::TcpListener)),
            Ty::UdpSocket => Ok(CType::Ext(ExtType::UdpSocket)),
            Ty::ChildProcess => Ok(CType::Ext(ExtType::ChildProcess)),
            Ty::ProcessOutput => Ok(CType::Ext(ExtType::ProcessOutput)),
            Ty::BufferedReader => Ok(CType::Ext(ExtType::BufferedReader)),
            Ty::BufferedWriter => Ok(CType::Ext(ExtType::BufferedWriter)),
            Ty::DateTime => Ok(CType::DateTime),
            Ty::Capability(kind) => Ok(CType::Capability(match kind.as_str() {
                "Fs" => CapKind::Fs,
                "Assets" => CapKind::Assets,
                "Args" => CapKind::Args,
                "Env" => CapKind::Env,
                "System" => CapKind::System,
                "Clock" => CapKind::Clock,
                "Stdin" => CapKind::Stdin,
                "Stdout" => CapKind::Stdout,
                "Stderr" => CapKind::Stderr,
                _ => CapKind::Fs,
            })),
            Ty::Result(inner, errors) => {
                let ok = self.c_type_from_ty(inner, span)?;
                let err = self.error_ctype(errors);
                Ok(CType::Result(self.result_type(ok, err)))
            }
            Ty::Map(key, value) => {
                let key = self.c_type_from_ty(key, span)?;
                let value = self.c_type_from_ty(value, span)?;
                Ok(CType::Map(self.intern_map(key, value)))
            }
            Ty::Set(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Set(self.intern_elem(inner)))
            }
            Ty::Queue(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Queue(self.intern_elem(inner)))
            }
            Ty::Stack(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Stack(self.intern_elem(inner)))
            }
            Ty::Deque(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Deque(self.intern_elem(inner)))
            }
            Ty::Iterator(inner) => {
                let inner = self.c_type_from_ty(inner, span)?;
                Ok(CType::Iterator(self.intern_elem(inner)))
            }
            Ty::TypeParam(_) => {
                Err(self.unsupported("generic type parameters in the native backend", span))
            }
            Ty::Generic(name, args) if args.is_empty() => {
                let path: Vec<String> = name.split('.').map(str::to_string).collect();
                if let Some(index) = self.resolve_struct_in(self.current_module, &path) {
                    Ok(CType::Struct(index))
                } else if let Some(ty) = self.resolve_alias_in(self.current_module, &path) {
                    Ok(ty)
                } else if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                    Ok(self.enum_ctype(index))
                } else {
                    Err(self.unsupported("this value type in the native backend", span))
                }
            }
            Ty::Generic(name, args) => {
                if let Some(index) = self.generic_structs.get(name).map(|_| ()).and_then(|()| {
                    let mut concrete = Vec::new();
                    for arg in args {
                        concrete.push(self.c_type_from_ty(arg, span).ok()?);
                    }
                    let key = self.generic_instance_key(name, &concrete);
                    self.generic_struct_instances.get(&key).copied()
                }) {
                    Ok(CType::Struct(index))
                } else {
                    Err(self.unsupported(
                        &format!("the generic type `{name}` in the native backend"),
                        span,
                    ))
                }
            }
            Ty::Function(params, ret, errors) => {
                if !errors.is_empty() {
                    return Err(
                        self.unsupported("throwing function values in the native backend", span)
                    );
                }
                let params = params
                    .iter()
                    .map(|param| self.c_type_from_ty(param, span))
                    .collect::<Cg<Vec<_>>>()?;
                let ret = self.c_type_from_ty(ret, span)?;
                Ok(CType::Function(self.intern_fn_type(params, ret)))
            }
            _ => Err(self.unsupported("this value type in the native backend", span)),
        }
    }

    fn ffi_type_supported(&self, ty: CType) -> bool {
        match ty {
            CType::Int
            | CType::Float
            | CType::Bool
            | CType::Text
            | CType::TextList
            | CType::IntList
            | CType::Unit
            | CType::Pointer => true,
            CType::Struct(index) => self.structs[index].fields.iter().all(|(_, field_ty)| {
                matches!(
                    field_ty,
                    CType::Int
                        | CType::Float
                        | CType::Bool
                        | CType::Text
                        | CType::TextList
                        | CType::IntList
                        | CType::Pointer
                ) || matches!(field_ty, CType::Struct(dep) if self.ffi_type_supported(CType::Struct(*dep)))
            }),
            _ => false,
        }
    }

    fn external_wrapper(&self, wrapper: &ExternalWrapper) -> String {
        let signature = &wrapper.signature;
        let params = if signature.params.is_empty() {
            "void".to_string()
        } else {
            signature
                .params
                .iter()
                .enumerate()
                .map(|(index, ty)| format!("{} p{index}", self.c_type_name(*ty)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut setup = String::new();
        let mut cleanup: Vec<String> = Vec::new();
        let mut temps = 0usize;
        let mut args = Vec::new();
        for (index, ty) in signature.params.iter().enumerate() {
            let code = self.ffi_to_c(
                &format!("p{index}"),
                *ty,
                &mut temps,
                &mut setup,
                &mut cleanup,
            );
            args.push(code);
        }
        let call = format!("{}({})", wrapper.symbol, args.join(", "));
        let mut body = setup;
        match signature.ret {
            CType::Unit => {
                body.push_str(&format!("    {call};\n"));
                for line in &cleanup {
                    body.push_str(line);
                    body.push('\n');
                }
            }
            ret => {
                let c_type = match ret {
                    CType::Text => "const char *".to_string(),
                    CType::TextList => "char **".to_string(),
                    CType::IntList => "int *".to_string(),
                    CType::Struct(index) => self.structs[index].name.clone(),
                    CType::Pointer => "void *".to_string(),
                    _ => self.c_type_name(ret),
                };
                body.push_str(&format!("    {c_type} mffi_result = {call};\n"));
                for line in &cleanup {
                    body.push_str(line);
                    body.push('\n');
                }
                let converted = match ret {
                    CType::Int | CType::Float | CType::Bool => "mffi_result".to_string(),
                    CType::Text => "m_ffi_text(mffi_result)".to_string(),
                    CType::TextList => {
                        let count = signature
                            .params
                            .iter()
                            .rposition(|ty| *ty == CType::IntList)
                            .map(|index| format!("(p{index}.len ? (size_t)p{index}.items[0] : 0)"));
                        match count {
                            Some(count) => format!("m_ffi_text_list(mffi_result, {count})"),
                            None => "m_ffi_text_list_scan(mffi_result)".to_string(),
                        }
                    }
                    CType::IntList => "m_ffi_int_list_scan(mffi_result)".to_string(),
                    CType::Struct(_) => self.c_to_morrow("mffi_result", ret),
                    CType::Number => "m_num_float(mffi_result)".to_string(),
                    CType::Pointer | CType::Enum(_) => "mffi_result".to_string(),
                    CType::Option(_)
                    | CType::StructList(_)
                    | CType::List(_)
                    | CType::Result(_)
                    | CType::PayloadEnum(_)
                    | CType::Capability(_)
                    | CType::Duration
                    | CType::DateTime
                    | CType::Json
                    | CType::Regex
                    | CType::File
                    | CType::TextBuilder
                    | CType::ArgParser
                    | CType::ParsedArgs
                    | CType::Range
                    | CType::Map(_)
                    | CType::Set(_)
                    | CType::Queue(_)
                    | CType::Stack(_)
                    | CType::Deque(_)
                    | CType::Iterator(_)
                    | CType::Ext(_) => "mffi_result".to_string(),
                    CType::Function(_) => unreachable!(),
                    CType::Unit => unreachable!(),
                };
                body.push_str(&format!("    return {converted};\n"));
            }
        }
        format!(
            "static {} {}({params}) {{\n{body}}}\n",
            self.c_type_name(signature.ret),
            signature.c_name
        )
    }

    /// Convert a Morrow-side value into the C representation a C header expects.
    /// Temporary buffers allocated for the call are declared in `setup` and
    /// released in `cleanup` after the native call returns.
    fn ffi_to_c(
        &self,
        expr: &str,
        ty: CType,
        temps: &mut usize,
        setup: &mut String,
        cleanup: &mut Vec<String>,
    ) -> String {
        match ty {
            CType::Text => format!("({expr})->data"),
            CType::TextList => {
                let name = format!("mffi_t{temps}");
                *temps += 1;
                setup.push_str(&format!(
                    "    char **{name} = m_ffi_text_list_to_c({expr});\n"
                ));
                cleanup.push(format!("    m_ffi_text_list_free({name}, {expr});"));
                name
            }
            CType::IntList => {
                let name = format!("mffi_t{temps}");
                *temps += 1;
                setup.push_str(&format!("    int *{name} = m_ffi_int_list_to_c({expr});\n"));
                cleanup.push(format!("    m_ffi_int_list_sync_free({name}, {expr});"));
                name
            }
            CType::Struct(index) => {
                let def = &self.structs[index];
                let fields = def
                    .fields
                    .iter()
                    .map(|(name, field_ty)| {
                        format!(
                            ".{} = {}",
                            c_field_name(name),
                            self.ffi_to_c(
                                &format!("({expr}).{name}"),
                                *field_ty,
                                temps,
                                setup,
                                cleanup
                            )
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({name}){{ {fields} }}", name = def.name)
            }
            _ => expr.to_string(),
        }
    }

    fn struct_text_list_count(&self, expr: &str, index: usize, field_name: &str) -> Option<String> {
        let lower = field_name.to_ascii_lowercase();
        self.structs[index]
            .fields
            .iter()
            .find(|(name, ty)| {
                if *ty != CType::Int || name == field_name {
                    return false;
                }
                let name = name.to_ascii_lowercase();
                name == "count"
                    || name == "len"
                    || name == "length"
                    || name == "size"
                    || name == format!("{lower}count")
                    || name == format!("{lower}_count")
                    || name == format!("{lower}len")
                    || name == format!("{lower}_len")
                    || name == format!("{lower}size")
                    || name == format!("{lower}_size")
            })
            .map(|(name, _)| format!("({expr}).{}", c_field_name(name)))
    }

    /// Convert a value returned from C into the Morrow-side representation.
    fn c_to_morrow(&self, expr: &str, ty: CType) -> String {
        match ty {
            CType::Text => format!("m_ffi_text({expr})"),
            CType::TextList => format!("m_ffi_text_list_scan({expr})"),
            CType::IntList => format!("m_ffi_int_list_scan({expr})"),
            CType::Struct(index) => {
                let def = &self.structs[index];
                let fields = def
                    .fields
                    .iter()
                    .map(|(name, field_ty)| {
                        if *field_ty == CType::TextList {
                            let field_expr = format!("({expr}).{}", c_field_name(name));
                            let converted = match self.struct_text_list_count(expr, index, name) {
                                Some(count) => {
                                    format!("m_ffi_text_list({field_expr}, (size_t)({count}))")
                                }
                                None => format!("m_ffi_text_list_scan({field_expr})"),
                            };
                            format!(".{name} = {converted}")
                        } else {
                            format!(
                                ".{name} = {}",
                                self.c_to_morrow(
                                    &format!("({expr}).{}", c_field_name(name)),
                                    *field_ty
                                )
                            )
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({name}){{ {fields} }}", name = def.c_name)
            }
            _ => expr.to_string(),
        }
    }

    fn collect_structs_from(&mut self, program: &Program, module: Option<usize>) -> Cg<()> {
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if !matches!(decl.kind, StructKind::Product) || !decl.generics.is_empty() {
                if module.is_none()
                    && matches!(decl.kind, StructKind::Product)
                    && !decl.generics.is_empty()
                {
                    self.generic_structs
                        .insert(decl.name.clone(), (decl.clone(), None));
                    continue;
                }
                if module.is_none() && !matches!(decl.kind, StructKind::Product) {
                    continue;
                }
                if module.is_none() {
                    return Err(self.unsupported(
                        &format!("generic type declaration `{}", decl.name),
                        item.span,
                    ));
                }
                continue;
            }
            let index = self.structs.len();
            let c_name = match module {
                Some(module) => format!("mst_m{}_{}", module, sanitize(&decl.name)),
                None => format!("mst_{}", sanitize(&decl.name)),
            };
            self.structs.push(StructDef {
                name: decl.name.clone(),
                c_name,
                fields: Vec::new(),
                defaults: HashMap::new(),
                valid: false,
                tuple_like: false,
                constructors: Vec::new(),
                init: None,
                auto_params: Vec::new(),
            });
            match module {
                Some(module) => {
                    self.modules[module]
                        .structs
                        .insert(decl.name.clone(), index);
                }
                None => {
                    self.main_structs.insert(decl.name.clone(), index);
                }
            }
        }
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if !matches!(decl.kind, StructKind::Product) || !decl.generics.is_empty() {
                continue;
            }
            let index = match module {
                Some(module) => self.modules[module].structs.get(&decl.name).copied(),
                None => self.main_structs.get(&decl.name).copied(),
            };
            let Some(index) = index else {
                continue;
            };
            let mut fields = Vec::new();
            let mut defaults = HashMap::new();
            let mut ok = true;
            for field in &decl.fields {
                match self.resolve_type_in(module, &field.ty) {
                    Ok(ty) if ty != CType::Unit => {
                        fields.push((field.name.clone(), ty));
                        if let Some(default) = &field.default {
                            defaults.insert(field.name.clone(), default.clone());
                        }
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                self.structs[index].fields = fields;
                self.structs[index].defaults = defaults;
                self.structs[index].valid = true;
                self.structs[index].constructors = decl.constructors.clone();
                self.structs[index].init = decl.init.clone();
                self.structs[index].auto_params = decl.auto_params.clone();
            } else {
                match module {
                    Some(module) => {
                        self.modules[module].structs.remove(&decl.name);
                    }
                    None => {
                        self.main_structs.remove(&decl.name);
                    }
                }
            }
        }
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else {
                continue;
            };
            if decl.generics.is_empty() {
                if let StructKind::Alias(inner) | StructKind::Distinct(inner) = &decl.kind {
                    if let Ok(ty) = self.resolve_type_in(module, inner) {
                        match module {
                            Some(module) => {
                                self.modules[module].aliases.insert(decl.name.clone(), ty);
                            }
                            None => {
                                self.aliases.insert(decl.name.clone(), ty);
                            }
                        }
                    }
                }
            }
        }
        for item in &program.items {
            let ItemKind::Enum(decl) = &item.kind else {
                continue;
            };
            if !decl.generics.is_empty() {
                continue;
            }
            let c_name = match module {
                Some(module) => format!("mst_m{}_{}", module, sanitize(&decl.name)),
                None => format!("mst_{}", sanitize(&decl.name)),
            };
            let index = self.enums.len();
            let pre_payload = decl
                .variants
                .iter()
                .any(|variant| !matches!(variant.fields, VariantFields::Unit));
            self.enums.push(EnumDef {
                name: decl.name.clone(),
                c_name: c_name.clone(),
                variants: HashMap::new(),
                variant_fields: HashMap::new(),
                is_payload: pre_payload,
                boxed_fields: std::collections::HashSet::new(),
            });
            if module.is_none() {
                self.main_enums.insert(decl.name.clone(), index);
            }
            let mut variants = HashMap::new();
            let mut variant_fields = HashMap::new();
            let mut is_payload = false;
            let mut ok = true;
            for (tag, variant) in decl.variants.iter().enumerate() {
                variants.insert(variant.name.clone(), tag as i64);
                let mut fields = Vec::new();
                match &variant.fields {
                    VariantFields::Unit => {}
                    VariantFields::Tuple(types) => {
                        is_payload = true;
                        for (position, ty) in types.iter().enumerate() {
                            match self.resolve_type_in(module, ty) {
                                Ok(field_ty) if field_ty != CType::Unit => {
                                    fields.push((format!("f{position}"), field_ty));
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                    }
                    VariantFields::Named(named) => {
                        is_payload = true;
                        for field in named {
                            match self.resolve_type_in(module, &field.ty) {
                                Ok(field_ty) if field_ty != CType::Unit => {
                                    fields.push((field.name.clone(), field_ty));
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                    }
                }
                if !ok {
                    break;
                }
                if !fields.is_empty() {
                    variant_fields.insert(variant.name.clone(), fields);
                }
            }
            if !ok || (module.is_some() && is_payload) {
                self.enums.pop();
                if module.is_none() {
                    self.main_enums.remove(&decl.name);
                }
                continue;
            }
            let mut boxed_fields = std::collections::HashSet::new();
            for (variant, fields) in &variant_fields {
                for (name, field_ty) in fields {
                    if *field_ty == CType::PayloadEnum(index) {
                        boxed_fields.insert(format!("{variant}.{name}"));
                    }
                }
            }
            let def = &mut self.enums[index];
            def.c_name = c_name;
            def.variants = variants;
            def.variant_fields = variant_fields;
            def.is_payload = is_payload;
            def.boxed_fields = boxed_fields;
        }
        Ok(())
    }

    fn register_builtin_error_enums(&mut self) {
        let entries: &[(&str, &[(&str, Option<(&str, CType)>)])] = &[
            (
                "IOError",
                &[
                    ("NotFound", None),
                    ("Denied", None),
                    ("Other", Some(("message", CType::Text))),
                ],
            ),
            ("ParseError", &[("Invalid", Some(("message", CType::Text)))]),
            ("OutOfRange", &[("Index", Some(("index", CType::Int)))]),
            (
                "JsonError",
                &[
                    ("InvalidSyntax", Some(("message", CType::Text))),
                    ("MissingField", Some(("message", CType::Text))),
                    ("NotSerializable", Some(("message", CType::Text))),
                ],
            ),
        ];
        for error_name in ["MediaError", "DbError", "NetError"] {
            if self.main_enums.contains_key(error_name) {
                continue;
            }
            let c_name = format!("mst_{}", sanitize(error_name));
            let mut variants = HashMap::new();
            let mut variant_fields = HashMap::new();
            for (tag, variant) in ["InvalidInput", "NotFound", "Conflict", "Unsupported"]
                .into_iter()
                .enumerate()
            {
                variants.insert(variant.to_string(), tag as i64);
                variant_fields.insert(
                    variant.to_string(),
                    vec![("message".to_string(), CType::Text)],
                );
            }
            let index = self.enums.len();
            self.enums.push(EnumDef {
                name: error_name.to_string(),
                c_name,
                variants,
                variant_fields,
                is_payload: true,
                boxed_fields: std::collections::HashSet::new(),
            });
            self.main_enums.insert(error_name.to_string(), index);
        }
        for (name, variants) in entries {
            if self.main_enums.contains_key(*name) {
                continue;
            }
            let c_name = format!("mst_{}", sanitize(name));
            let mut variant_map = HashMap::new();
            let mut variant_fields = HashMap::new();
            let mut is_payload = false;
            for (tag, (variant, field)) in variants.iter().enumerate() {
                variant_map.insert((*variant).to_string(), tag as i64);
                if let Some((field_name, ty)) = field {
                    is_payload = true;
                    variant_fields.insert(
                        (*variant).to_string(),
                        vec![((*field_name).to_string(), *ty)],
                    );
                }
            }
            let index = self.enums.len();
            self.enums.push(EnumDef {
                name: (*name).to_string(),
                c_name,
                variants: variant_map,
                variant_fields,
                is_payload,
                boxed_fields: std::collections::HashSet::new(),
            });
            self.main_enums.insert((*name).to_string(), index);
        }
    }

    fn collect_main(&mut self, program: &Program) -> Cg<()> {
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
                    if !function.generics.is_empty() {
                        self.generic_functions
                            .insert(function.name.clone(), (function.clone(), None));
                        continue;
                    }
                    let signature = self.signature_for(function, None)?;
                    self.functions.insert(function.name.clone(), signature);
                }
                ItemKind::Constant(constant) => {
                    let ty = match &constant.ty {
                        Some(ty) => self.resolve_type(ty)?,
                        None => self.literal_type(&constant.value)?,
                    };
                    if ty == CType::Unit {
                        return Err(self.unsupported("a `Unit` constant", constant.value.span));
                    }
                    if !self.const_value_supported(&constant.value, ty) {
                        return Err(self.unsupported(
                            "a computed constant in native code",
                            constant.value.span,
                        ));
                    }
                    self.constants.insert(
                        constant.name.clone(),
                        ConstDef {
                            ty,
                            value: constant.value.clone(),
                        },
                    );
                }
                ItemKind::GlobalVar(variable) => {
                    let ty = match (&variable.ty, &variable.value) {
                        (Some(ty), _) => self.resolve_type_in(None, ty)?,
                        (None, Some(value)) => self.ty(value)?,
                        (None, None) => {
                            return Err(self.unsupported(
                                &format!("the untyped global `{}`", variable.name),
                                item.span,
                            ))
                        }
                    };
                    let c_name = format!("mg_{}", sanitize(&variable.name));
                    self.globals.insert(
                        variable.name.clone(),
                        GlobalDef {
                            c_name,
                            ty,
                            mutable: true,
                            value: variable.value.clone(),
                        },
                    );
                }
                ItemKind::Use(_) | ItemKind::Struct(_) | ItemKind::Enum(_) => {}
                ItemKind::Extend(_) => {}
                // Trait declarations describe required methods and defaults;
                // concrete implementations arrive through `extend` blocks and
                // are dispatched statically by the method tables.
                ItemKind::Trait(_) => {}
                ItemKind::Unsupported { keyword } => {
                    return Err(self.unsupported(&format!("the `{keyword}` declaration"), item.span))
                }
            }
        }
        Ok(())
    }

    fn collect_record_types(&mut self, _program: &Program) -> Cg<()> {
        fn collect_tuples(this: &mut Codegen<'_>, ty: &Ty, span: Span) -> Cg<()> {
            match ty {
                Ty::Tuple(elements) => {
                    this.register_tuple_type(elements, span)?;
                    for element in elements {
                        collect_tuples(this, element, span)?;
                    }
                }
                Ty::List(inner)
                | Ty::Set(inner)
                | Ty::Queue(inner)
                | Ty::Stack(inner)
                | Ty::Deque(inner)
                | Ty::Option(inner)
                | Ty::Iterator(inner)
                | Ty::Array(inner, _)
                | Ty::Slice(inner) => collect_tuples(this, inner, span)?,
                Ty::Map(k, v) => {
                    collect_tuples(this, k, span)?;
                    collect_tuples(this, v, span)?;
                }
                Ty::Result(ok, _) => collect_tuples(this, ok, span)?,
                Ty::Function(params, ret, _) => {
                    for param in params {
                        collect_tuples(this, param, span)?;
                    }
                    collect_tuples(this, ret, span)?;
                }
                _ => {}
            }
            Ok(())
        }
        let types: Vec<Ty> = self.types.values().cloned().collect();
        let span = Span::new(0, 0);
        for ty in &types {
            collect_nested_records(self, ty, span)?;
        }
        for ty in &types {
            if let Ty::Record(fields) = ty {
                self.register_record_type(fields, span)?;
            }
            collect_tuples(self, ty, span)?;
        }
        Ok(())
    }

    fn register_tuple_type(&mut self, elements: &[Ty], span: Span) -> Cg<()> {
        let key = tuple_key(elements);
        if self.tuple_structs.contains_key(&key) {
            return Ok(());
        }
        let index = self.structs.len();
        let c_name = format!("mtup_{index}");
        self.structs.push(StructDef {
            name: "Tuple".into(),
            c_name,
            fields: Vec::new(),
            defaults: HashMap::new(),
            valid: false,
            tuple_like: true,
            constructors: Vec::new(),
            init: None,
            auto_params: Vec::new(),
        });
        self.tuple_structs.insert(key, index);
        let mut resolved = Vec::new();
        for (position, ty) in elements.iter().enumerate() {
            match self.c_type_from_ty(ty, span) {
                Ok(field_ty) => resolved.push((format!("f{position}"), field_ty)),
                Err(_) => return Ok(()),
            }
        }
        self.structs[index].fields = resolved;
        self.structs[index].valid = true;
        Ok(())
    }

    fn register_record_type(&mut self, fields: &[(String, Ty)], span: Span) -> Cg<()> {
        let key = record_key(fields);
        if self.record_structs.contains_key(&key) {
            return Ok(());
        }
        for (_name, ty) in fields {
            if let Ty::Record(nested) = ty {
                self.register_record_type(nested, span)?;
            }
        }
        let mut matching = None;
        for index in 0..self.structs.len() {
            if !self.structs[index].valid || self.structs[index].tuple_like {
                continue;
            }
            let def_fields = self.structs[index].fields.clone();
            if def_fields.len() != fields.len() {
                continue;
            }
            let mut ok = true;
            for (name, ty) in fields {
                let Some((_, field_ty)) = def_fields.iter().find(|(field, _)| field == name) else {
                    ok = false;
                    break;
                };
                match self.c_type_from_ty(ty, span) {
                    Ok(resolved) if resolved == *field_ty => {}
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                matching = Some(index);
                break;
            }
        }
        if let Some(index) = matching {
            self.record_structs.insert(key, index);
            return Ok(());
        }
        let index = self.structs.len();
        let c_name = format!("mrec_{index}");
        self.structs.push(StructDef {
            name: "Record".into(),
            c_name,
            fields: Vec::new(),
            defaults: HashMap::new(),
            valid: false,
            tuple_like: false,
            constructors: Vec::new(),
            init: None,
            auto_params: Vec::new(),
        });
        self.record_structs.insert(key, index);
        let mut resolved = Vec::new();
        for (name, ty) in fields {
            match self.c_type_from_ty(ty, span) {
                Ok(field_ty) => resolved.push((name.clone(), field_ty)),
                Err(_) => return Ok(()),
            }
        }
        self.structs[index].fields = resolved;
        self.structs[index].valid = true;
        Ok(())
    }

    fn collect_methods_from(
        &mut self,
        program: &Program,
        module: Option<usize>,
        pending: &mut Vec<PendingBody>,
    ) -> Cg<()> {
        let mut trait_defaults: HashMap<String, Vec<FnDecl>> = HashMap::new();
        let builtin_traits = parse_program(morrow_semantics::BUILTIN_TRAITS_SOURCE);
        for item in builtin_traits
            .program
            .items
            .iter()
            .chain(program.items.iter())
        {
            if let ItemKind::Trait(decl) = &item.kind {
                let entry = trait_defaults.entry(decl.name.clone()).or_default();
                for method in &decl.methods {
                    if !method.is_abstract && !entry.iter().any(|item| item.name == method.name) {
                        entry.push(method.clone());
                    }
                }
            }
        }
        for item in &program.items {
            match &item.kind {
                ItemKind::Struct(decl) if !decl.methods.is_empty() => {
                    if !decl.generics.is_empty() {
                        let instances: Vec<(usize, HashMap<String, CType>)> = self
                            .generic_struct_substs
                            .iter()
                            .filter(|(index, _)| self.structs[**index].name == decl.name)
                            .map(|(index, subst)| (*index, subst.clone()))
                            .collect();
                        for (index, subst) in instances {
                            let saved = std::mem::replace(&mut self.type_subst, subst);
                            for method in &decl.methods {
                                self.collect_method(index, method, module, pending);
                            }
                            self.type_subst = saved;
                        }
                        continue;
                    }
                    let index = match module {
                        Some(module) => self.modules[module].structs.get(&decl.name).copied(),
                        None => self.main_structs.get(&decl.name).copied(),
                    };
                    if let Some(index) = index {
                        for method in &decl.methods {
                            self.collect_method(index, method, module, pending);
                        }
                    }
                }
                ItemKind::Extend(decl) => {
                    let TypeKind::Path { path, args } = &decl.target.kind else {
                        continue;
                    };
                    if !args.is_empty() {
                        let Some(target_name) = path.last() else {
                            continue;
                        };
                        let instances: Vec<(usize, HashMap<String, CType>)> = self
                            .generic_struct_substs
                            .iter()
                            .filter(|(index, _)| self.structs[**index].name == *target_name)
                            .map(|(index, subst)| (*index, subst.clone()))
                            .collect();
                        for (index, subst) in instances {
                            let saved = std::mem::replace(&mut self.type_subst, subst);
                            for method in &decl.methods {
                                self.collect_method(index, method, module, pending);
                            }
                            for trait_ty in &decl.traits {
                                let TypeKind::Path {
                                    path: trait_path, ..
                                } = &trait_ty.kind
                                else {
                                    continue;
                                };
                                let Some(trait_name) = trait_path.last() else {
                                    continue;
                                };
                                let Some(defaults) = trait_defaults.get(trait_name).cloned() else {
                                    continue;
                                };
                                for default in defaults {
                                    if decl
                                        .methods
                                        .iter()
                                        .any(|method| method.name == default.name)
                                    {
                                        continue;
                                    }
                                    let mut adapted = default.clone();
                                    for param in &mut adapted.params {
                                        param.ty =
                                            substitute_self_with_target(&param.ty, &decl.target);
                                    }
                                    if let Some(ret) = &mut adapted.ret {
                                        *ret = substitute_self_with_target(ret, &decl.target);
                                    }
                                    if !adapted.params.is_empty()
                                        && adapted.params[0].name == "self"
                                    {
                                        adapted.params[0].ty = decl.target.clone();
                                    }
                                    self.collect_method(index, &adapted, module, pending);
                                }
                            }
                            self.type_subst = saved;
                        }
                        continue;
                    }
                    let index = self.resolve_struct_in(module, path);
                    let Some(index) = index else {
                        if let Some(enum_index) = self.resolve_enum_in(module, path) {
                            for method in &decl.methods {
                                self.collect_enum_method(enum_index, method, module, pending);
                            }
                        }
                        continue;
                    };
                    for method in &decl.methods {
                        self.collect_method(index, method, module, pending);
                    }
                    // Materialize default methods of implemented traits as
                    // static methods of the target type. `Self` becomes the
                    // concrete target, so calls are resolved at compile time.
                    let target_name = self.structs[index].name.clone();
                    for trait_ty in &decl.traits {
                        let TypeKind::Path { path, .. } = &trait_ty.kind else {
                            continue;
                        };
                        let Some(trait_name) = path.last() else {
                            continue;
                        };
                        let Some(defaults) = trait_defaults.get(trait_name).cloned() else {
                            continue;
                        };
                        for default in defaults {
                            if decl
                                .methods
                                .iter()
                                .any(|method| method.name == default.name)
                            {
                                continue;
                            }
                            let mut adapted = default.clone();
                            for param in &mut adapted.params {
                                param.ty = substitute_self_type(&param.ty, &target_name);
                            }
                            if let Some(ret) = &mut adapted.ret {
                                *ret = substitute_self_type(ret, &target_name);
                            }
                            self.collect_method(index, &adapted, module, pending);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn collect_method(
        &mut self,
        struct_index: usize,
        method: &FnDecl,
        module: Option<usize>,
        pending: &mut Vec<PendingBody>,
    ) {
        if !method.generics.is_empty() {
            self.generic_methods.insert(
                (struct_index, method.name.clone()),
                (method.clone(), module),
            );
            return;
        }
        if !method.requires.is_empty()
            || !method.ensures.is_empty()
            || method.is_unsafe
            || method.is_comptime
        {
            return;
        }
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        let mut defaults = Vec::new();
        let mut variadic = false;
        let mut mut_self = false;
        for (param_index, param) in method.params.iter().enumerate() {
            if param_index == 0 && param.name == "self" {
                mut_self = param.mode == ParamMode::Write;
                params.push(CType::Struct(struct_index));
                param_names.push(param.name.clone());
                defaults.push(None);
                continue;
            }
            if param.mode == ParamMode::Write {
                return;
            }
            let Ok(ty) = self.resolve_type_in(module, &param.ty) else {
                return;
            };
            if param.variadic {
                let list = self.intern_list(ty);
                params.push(list);
                param_names.push(param.name.clone());
                defaults.push(None);
                variadic = true;
                continue;
            }
            if ty == CType::Unit {
                return;
            }
            params.push(ty);
            param_names.push(param.name.clone());
            defaults.push(param.default.clone());
        }
        if method.params.is_empty() || method.params[0].name != "self" {
            return;
        }
        let ret = match &method.ret {
            Some(ty) => match self.resolve_type_in(module, ty) {
                Ok(ty) => ty,
                Err(_) => return,
            },
            None => CType::Unit,
        };
        let throws = method
            .throws
            .first()
            .and_then(|ty| self.resolve_type_in(module, ty).ok());
        let c_name = format!(
            "mfn_{}_{}",
            sanitize(&self.structs[struct_index].c_name),
            sanitize(&method.name)
        );
        let signature = FnSig {
            params: params.clone(),
            ret,
            c_name: c_name.clone(),
            mut_self,
            throws,
            param_names: param_names.clone(),
            defaults: defaults.clone(),
            variadic,
        };
        self.methods.insert(
            (struct_index, method.name.clone()),
            MethodSig {
                params,
                ret,
                c_name,
                mut_self,
                throws,
                param_names,
                defaults,
                variadic,
            },
        );
        pending.push(PendingBody {
            module,
            function: method.clone(),
            signature,
            subst: self.type_subst.clone(),
        });
    }

    fn collect_enum_method(
        &mut self,
        enum_index: usize,
        method: &FnDecl,
        module: Option<usize>,
        pending: &mut Vec<PendingBody>,
    ) {
        if !method.generics.is_empty() {
            self.generic_enum_methods
                .insert((enum_index, method.name.clone()), (method.clone(), module));
            return;
        }
        if !method.requires.is_empty()
            || !method.ensures.is_empty()
            || method.is_unsafe
            || method.is_comptime
        {
            return;
        }
        if method.params.is_empty() || method.params[0].name != "self" {
            return;
        }
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        let mut defaults = Vec::new();
        let mut variadic = false;
        let mut mut_self = false;
        for (param_index, param) in method.params.iter().enumerate() {
            if param_index == 0 && param.name == "self" {
                mut_self = param.mode == ParamMode::Write;
                params.push(self.enum_ctype(enum_index));
                param_names.push(param.name.clone());
                defaults.push(None);
                continue;
            }
            if param.mode == ParamMode::Write {
                return;
            }
            let Ok(ty) = self.resolve_type_in(module, &param.ty) else {
                return;
            };
            if param.variadic {
                let list = self.intern_list(ty);
                params.push(list);
                param_names.push(param.name.clone());
                defaults.push(None);
                variadic = true;
                continue;
            }
            if ty == CType::Unit {
                return;
            }
            params.push(ty);
            param_names.push(param.name.clone());
            defaults.push(param.default.clone());
        }
        let ret = match &method.ret {
            Some(ty) => match self.resolve_type_in(module, ty) {
                Ok(ty) => ty,
                Err(_) => return,
            },
            None => CType::Unit,
        };
        let throws = method
            .throws
            .first()
            .and_then(|ty| self.resolve_type_in(module, ty).ok());
        let c_name = format!(
            "mfn_enum_{}_{}",
            sanitize(&self.enums[enum_index].c_name),
            sanitize(&method.name)
        );
        let signature = FnSig {
            params: params.clone(),
            ret,
            c_name: c_name.clone(),
            mut_self,
            throws,
            param_names: param_names.clone(),
            defaults: defaults.clone(),
            variadic,
        };
        self.enum_methods.insert(
            (enum_index, method.name.clone()),
            MethodSig {
                params,
                ret,
                c_name,
                mut_self,
                throws,
                param_names,
                defaults,
                variadic,
            },
        );
        pending.push(PendingBody {
            module,
            function: method.clone(),
            signature,
            subst: self.type_subst.clone(),
        });
    }

    fn collect_module(
        &mut self,
        module_index: usize,
        module: &NativeModule,
        pending: &mut Vec<PendingBody>,
        externals: &mut Vec<ExternalWrapper>,
    ) {
        for item in &module.program.items {
            match &item.kind {
                ItemKind::Constant(constant) => {
                    let Some(ty) = constant
                        .ty
                        .as_ref()
                        .and_then(|ty| self.resolve_type_in(Some(module_index), ty).ok())
                    else {
                        continue;
                    };
                    if ty == CType::Unit || !self.const_value_supported(&constant.value, ty) {
                        continue;
                    }
                    self.modules[module_index].constants.insert(
                        constant.name.clone(),
                        ConstDef {
                            ty,
                            value: constant.value.clone(),
                        },
                    );
                }
                ItemKind::Function(function) => {
                    if let Some(message) = panic_message(function) {
                        if message.starts_with("external C function `") {
                            if module.library.is_none() {
                                continue;
                            }
                            let Ok(mut signature) =
                                self.signature_for(function, Some(module_index))
                            else {
                                continue;
                            };
                            if function.name.starts_with("rl")
                                || function.name == "swInit"
                                || !signature
                                    .params
                                    .iter()
                                    .all(|ty| self.ffi_type_supported(*ty))
                                || !self.ffi_type_supported(signature.ret)
                            {
                                continue;
                            }
                            signature.c_name =
                                format!("mfn_m{}_{}", module_index, sanitize(&function.name));
                            externals.push(ExternalWrapper {
                                signature: signature.clone(),
                                symbol: function.name.clone(),
                            });
                            self.modules[module_index]
                                .functions
                                .insert(function.name.clone(), signature);
                        }
                        // Other header-only declarations cannot run natively.
                        continue;
                    }
                    let Ok(mut signature) = self.signature_for(function, Some(module_index)) else {
                        continue;
                    };
                    signature.c_name =
                        format!("mfn_m{}_{}", module_index, sanitize(&function.name));
                    self.modules[module_index]
                        .functions
                        .insert(function.name.clone(), signature.clone());
                    pending.push(PendingBody {
                        module: Some(module_index),
                        function: function.clone(),
                        signature,
                        subst: HashMap::new(),
                    });
                }
                _ => {}
            }
        }
    }

    fn const_value_supported(&self, expr: &Expr, ty: CType) -> bool {
        match ty {
            CType::Unit => false,
            CType::Struct(index) => {
                let body = match &expr.kind {
                    ExprKind::Object(fields) => fields,
                    ExprKind::StructLit { fields, .. } => fields,
                    _ => return false,
                };
                for (name, field_ty) in &self.structs[index].fields {
                    if let Some((_, value)) = body.iter().find(|(field, _)| field == name) {
                        if !self.const_value_supported(value, *field_ty) {
                            return false;
                        }
                    }
                }
                true
            }
            _ => match &expr.kind {
                ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) => true,
                ExprKind::Text(parts) => parts
                    .iter()
                    .all(|part| matches!(part, TextPart::Literal(_))),
                _ => false,
            },
        }
    }

    fn module_index(&self, spelling: &str) -> Option<usize> {
        self.modules
            .iter()
            .position(|module| module.names.iter().any(|name| name == spelling))
    }

    fn qualified_module(&self, prefix: &str) -> Option<usize> {
        if let Some(name) = self.qualified.get(prefix) {
            self.module_index(name)
        } else {
            self.module_index(prefix)
        }
    }

    fn resolve_struct_in(&self, module: Option<usize>, path: &[String]) -> Option<usize> {
        match path {
            [name] => {
                if let Some(current) = module {
                    if let Some(index) = self.modules[current].structs.get(name) {
                        return Some(*index);
                    }
                }
                if let Some(index) = self.main_structs.get(name) {
                    return Some(*index);
                }
                for index in 0..self.modules.len() {
                    if self.module_project.get(index).copied().unwrap_or(false) {
                        if let Some(found) = self.modules[index].structs.get(name) {
                            return Some(*found);
                        }
                    }
                }
                for spelling in &self.unqualified {
                    if let Some(index) = self.module_index(spelling) {
                        if let Some(found) = self.modules[index].structs.get(name) {
                            return Some(*found);
                        }
                    }
                }
                None
            }
            [prefix, name] => {
                let index = self.qualified_module(prefix)?;
                self.modules[index].structs.get(name).copied()
            }
            _ => None,
        }
    }

    fn resolve_alias_in(&self, module: Option<usize>, path: &[String]) -> Option<CType> {
        match path {
            [name] => {
                if let Some(current) = module {
                    if let Some(ty) = self.modules[current].aliases.get(name) {
                        return Some(*ty);
                    }
                }
                if let Some(ty) = self.aliases.get(name) {
                    return Some(*ty);
                }
                for index in 0..self.modules.len() {
                    if self.module_project.get(index).copied().unwrap_or(false) {
                        if let Some(ty) = self.modules[index].aliases.get(name) {
                            return Some(*ty);
                        }
                    }
                }
                for spelling in &self.unqualified {
                    if let Some(index) = self.module_index(spelling) {
                        if let Some(ty) = self.modules[index].aliases.get(name) {
                            return Some(*ty);
                        }
                    }
                }
                None
            }
            [prefix, name] => {
                let index = self.qualified_module(prefix)?;
                self.modules[index].aliases.get(name).copied()
            }
            _ => None,
        }
    }

    fn resolve_function(&self, path: &[String]) -> Option<FnSig> {
        match path {
            [name] => {
                if let Some(current) = self.current_module {
                    if let Some(signature) = self.modules[current].functions.get(name) {
                        return Some(signature.clone());
                    }
                }
                if let Some(signature) = self.functions.get(name) {
                    return Some(signature.clone());
                }
                for spelling in &self.unqualified {
                    if let Some(index) = self.module_index(spelling) {
                        if let Some(signature) = self.modules[index].functions.get(name) {
                            return Some(signature.clone());
                        }
                    }
                }
                for index in 0..self.modules.len() {
                    if self.module_project.get(index).copied().unwrap_or(false) {
                        if let Some(signature) = self.modules[index].functions.get(name) {
                            return Some(signature.clone());
                        }
                    }
                }
                None
            }
            [prefix, name] => {
                let index = self.qualified_module(prefix)?;
                self.modules[index].functions.get(name).cloned()
            }
            _ => None,
        }
    }

    fn resolve_constant(&self, path: &[String]) -> Option<ConstDef> {
        match path {
            [name] => {
                if let Some(current) = self.current_module {
                    if let Some(constant) = self.modules[current].constants.get(name) {
                        return Some(constant.clone());
                    }
                }
                if let Some(constant) = self.constants.get(name) {
                    return Some(constant.clone());
                }
                for spelling in &self.unqualified {
                    if let Some(index) = self.module_index(spelling) {
                        if let Some(constant) = self.modules[index].constants.get(name) {
                            return Some(constant.clone());
                        }
                    }
                }
                for index in 0..self.modules.len() {
                    if self.module_project.get(index).copied().unwrap_or(false) {
                        if let Some(constant) = self.modules[index].constants.get(name) {
                            return Some(constant.clone());
                        }
                    }
                }
                None
            }
            [prefix, name] => {
                let index = self.qualified_module(prefix)?;
                self.modules[index].constants.get(name).cloned()
            }
            _ => None,
        }
    }

    fn signature_for(&self, function: &FnDecl, module: Option<usize>) -> Cg<FnSig> {
        if !function.requires.is_empty() || !function.ensures.is_empty() {
            return Err(self.unsupported("contracts in the native backend", function.span));
        }
        if function.is_unsafe || function.is_comptime {
            return Err(self.unsupported(
                "`unsafe` or `comptime` functions in the native backend",
                function.span,
            ));
        }
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        let mut defaults = Vec::new();
        let mut variadic = false;
        for param in &function.params {
            if param.mode == ParamMode::Write {
                return Err(
                    self.unsupported("`mut` parameters in the native backend", param.ty.span)
                );
            }
            let ty = self.resolve_type_in(module, &param.ty)?;
            if param.variadic {
                params.push(self.intern_list(ty));
                param_names.push(param.name.clone());
                defaults.push(None);
                variadic = true;
                continue;
            }
            if ty == CType::Unit {
                return Err(self.unsupported("`Unit` parameters", param.ty.span));
            }
            params.push(ty);
            param_names.push(param.name.clone());
            defaults.push(param.default.clone());
        }
        let ret = match &function.ret {
            Some(ty) => self.resolve_type_in(module, ty)?,
            None => CType::Unit,
        };
        let throws = match function.throws.first() {
            Some(ty) => Some(self.resolve_type_in(module, ty)?),
            None => None,
        };
        Ok(FnSig {
            params,
            ret,
            c_name: c_function_name(&function.name),
            mut_self: false,
            throws,
            param_names,
            defaults,
            variadic,
        })
    }

    fn resolve_type(&self, ty: &TypeExpr) -> Cg<CType> {
        self.resolve_type_in(self.current_module, ty)
    }

    fn option_type(&self, inner: CType) -> usize {
        let mut types = self.option_types.borrow_mut();
        if let Some(index) = types.iter().position(|ty| *ty == inner) {
            return index;
        }
        types.push(inner);
        types.len() - 1
    }

    fn resolve_enum_in(&self, module: Option<usize>, path: &[String]) -> Option<usize> {
        match path {
            [name] => {
                if let Some(current) = module {
                    for (index, def) in self.enums.iter().enumerate() {
                        if def.name == *name
                            && def.c_name == format!("mst_m{}_{}", current, sanitize(name))
                        {
                            return Some(index);
                        }
                    }
                }
                if let Some(index) = self.main_enums.get(name) {
                    return Some(*index);
                }
                for index in 0..self.modules.len() {
                    if self.module_project.get(index).copied().unwrap_or(false) {
                        let c_name = format!("mst_m{}_{}", index, sanitize(name));
                        if let Some(found) = self
                            .enums
                            .iter()
                            .position(|def| def.name == *name && def.c_name == c_name)
                        {
                            return Some(found);
                        }
                    }
                }
                self.enums
                    .iter()
                    .position(|def| def.name == *name && !def.c_name.starts_with("mst_m"))
            }
            _ => None,
        }
    }

    fn enum_ctype(&self, index: usize) -> CType {
        if self.enums.get(index).is_some_and(|def| def.is_payload) {
            CType::PayloadEnum(index)
        } else {
            CType::Enum(index)
        }
    }

    fn enum_constant(&self, enum_index: usize, variant: &str) -> Option<String> {
        let def = self.enums.get(enum_index)?;
        def.variants
            .contains_key(variant)
            .then(|| format!("{}_{}", def.c_name, sanitize(variant)))
    }

    fn enum_tag_name(&self, enum_index: usize, variant: &str) -> Option<String> {
        let def = self.enums.get(enum_index)?;
        def.variants
            .contains_key(variant)
            .then(|| format!("{}_tag_{}", def.c_name, sanitize(variant)))
    }

    fn enum_unit_value(&self, enum_index: usize, variant: &str) -> Option<String> {
        let def = self.enums.get(enum_index)?;
        if def.is_payload {
            let tag = self.enum_tag_name(enum_index, variant)?;
            Some(format!("(({}){{ .tag = {tag} }})", def.c_name))
        } else {
            self.enum_constant(enum_index, variant)
        }
    }

    fn enum_constant_direct(&self, expr: &Expr) -> Option<String> {
        let ExprKind::Path(path) = &expr.kind else {
            return None;
        };
        if path.len() == 2 {
            if let Some(index) = self.main_enums.get(&path[0]).copied() {
                return self.enum_unit_value(index, &path[1]);
            }
        }
        None
    }

    fn enum_field_is_boxed(enum_index: usize, field_ty: CType) -> bool {
        field_ty == CType::PayloadEnum(enum_index)
    }

    fn enum_variant_value(
        &self,
        enum_index: usize,
        variant: &str,
        fields: &[(String, String)],
    ) -> String {
        let def = &self.enums[enum_index];
        let Some(tag) = self.enum_tag_name(enum_index, variant) else {
            return format!("({}){{0}}", def.c_name);
        };
        if !def.is_payload {
            return self
                .enum_unit_value(enum_index, variant)
                .unwrap_or_else(|| format!("({})0", def.c_name));
        }
        let mut parts = Vec::new();
        for (name, code) in fields {
            parts.push(format!(".f_{} = {code}", sanitize(name)));
        }
        format!(
            "({}){{ .tag = {tag}, .u = {{ .v_{} = {{ {} }} }} }}",
            def.c_name,
            sanitize(variant),
            parts.join(", ")
        )
    }

    fn payload_enum_value(
        &mut self,
        enum_index: usize,
        variant: &str,
        fields: &[(String, Expr)],
        span: Span,
    ) -> Cg<String> {
        let Some(def) = self.enums.get(enum_index).cloned() else {
            return Err(self.unsupported("this enum variant", span));
        };
        let Some(tag) = self.enum_tag_name(enum_index, variant) else {
            return Err(self.unsupported(&format!("the enum variant `.{variant}`"), span));
        };
        if def.is_payload {
            let variant_fields = def.variant_fields.get(variant).cloned().unwrap_or_default();
            let mut parts = Vec::new();
            for (position, (field_name, field_ty)) in variant_fields.iter().enumerate() {
                let given = fields
                    .iter()
                    .find(|(name, _)| name == field_name)
                    .or_else(|| {
                        fields
                            .iter()
                            .find(|(name, _)| name == &format!("f{position}"))
                    })
                    .or_else(|| fields.get(position).filter(|(name, _)| name.is_empty()));
                let value = match given {
                    Some((_, value)) => self.coerce_expr(value, *field_ty)?,
                    None => {
                        return Err(self.unsupported(
                            &format!("the payload field `{field_name}` of `{}`", def.name),
                            span,
                        ))
                    }
                };
                if Self::enum_field_is_boxed(enum_index, *field_ty) {
                    let c_ty = self.c_type_name(*field_ty);
                    let temp = self.bind("box", *field_ty);
                    self.line(&format!(
                        "{c_ty} *{temp} = ({c_ty} *)malloc(sizeof({c_ty})); *{temp} = {value};"
                    ));
                    parts.push(format!(".f_{} = {temp}", sanitize(field_name)));
                } else {
                    parts.push(format!(".f_{} = {value}", sanitize(field_name)));
                }
            }
            Ok(format!(
                "({}){{ .tag = {tag}, .u = {{ .v_{} = {{ {} }} }} }}",
                def.c_name,
                sanitize(variant),
                parts.join(", ")
            ))
        } else if fields.is_empty() {
            self.enum_unit_value(enum_index, variant)
                .ok_or_else(|| self.unsupported("this enum variant", span))
        } else {
            Err(self.unsupported("payload fields on a unit enum", span))
        }
    }

    fn convert_code(&self, code: &str, from: CType, to: CType) -> Cg<String> {
        if from == to {
            return Ok(code.to_string());
        }
        match (from, to) {
            (CType::Struct(a), CType::Struct(b))
                if self.structs[a].fields.len() == self.structs[b].fields.len()
                    && self.structs[a]
                        .fields
                        .iter()
                        .zip(&self.structs[b].fields)
                        .all(|((_, left), (_, right))| left == right) =>
            {
                let fields = self.structs[a]
                    .fields
                    .iter()
                    .zip(&self.structs[b].fields)
                    .map(|((from_name, _), (to_name, _))| {
                        format!(".{to_name} = ({code}).{from_name}")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                Ok(format!("(({}){{ {fields} }})", self.c_type_name(to)))
            }
            (CType::Int, CType::Number) => Ok(format!("m_num_int({code})")),
            (CType::Float, CType::Number) => Ok(format!("m_num_float({code})")),
            (CType::Number, CType::Int) => Ok(format!("m_num_to_int({code})")),
            (CType::Number, CType::Float) => Ok(format!("m_num_to_float({code})")),
            (CType::Int, CType::Float) => Ok(format!("((double)({code}))")),
            (CType::Int, CType::Text) => Ok(format!("m_rt_char_to_text({code})")),
            (CType::Float, CType::Int) => Ok(format!("((int64_t)({code}))")),
            (CType::Option(id), other) => {
                let inner = self.option_types.borrow()[id];
                if inner == other {
                    Ok(format!("m_opt_{id}_unwrap({code})"))
                } else {
                    Err(self.unsupported(
                        "this option conversion in the native backend",
                        Span::new(0, 0),
                    ))
                }
            }
            (other, CType::Option(id)) => {
                let inner = self.option_types.borrow()[id];
                if inner == other {
                    Ok(format!("m_opt_{id}_some({code})"))
                } else {
                    Err(self.unsupported(
                        "this option conversion in the native backend",
                        Span::new(0, 0),
                    ))
                }
            }
            _ => Err(self.unsupported(
                &format!("this implicit conversion ({from:?} to {to:?}) in the native backend"),
                Span::new(0, 0),
            )),
        }
    }

    fn variant_by_type(&mut self, ty: CType, name: &str, args: &[Expr], span: Span) -> Cg<String> {
        match ty {
            CType::Option(id) => {
                if name == "None" && args.is_empty() {
                    return Ok(format!("m_opt_{id}_none()"));
                }
                if name == "Some" && args.len() == 1 {
                    let inner = self.option_types.borrow()[id];
                    let value = self.coerce_expr(&args[0], inner)?;
                    return Ok(format!("m_opt_{id}_some({value})"));
                }
                Err(self.unsupported("this Option variant", span))
            }
            CType::Result(id) => {
                let (ok_ty, err_ty) = self.result_types.borrow()[id];
                if name == "Ok" && args.len() == 1 {
                    let value = self.coerce_expr(&args[0], ok_ty)?;
                    return Ok(format!("m_res_{id}_ok({value})"));
                }
                if name == "Err" && args.len() == 1 {
                    let value = self.coerce_expr(&args[0], err_ty)?;
                    return Ok(format!("m_res_{id}_err({value})"));
                }
                Err(self.unsupported("this Result variant", span))
            }
            CType::Enum(enum_index) | CType::PayloadEnum(enum_index) => {
                if !self.enums[enum_index].variants.contains_key(name) {
                    return Err(self.unsupported(&format!("the enum variant `.{name}`"), span));
                }
                let variant_fields = self.enums[enum_index]
                    .variant_fields
                    .get(name)
                    .cloned()
                    .unwrap_or_default();
                let is_payload = self.enums[enum_index].is_payload;
                let c_name = self.enums[enum_index].c_name.clone();
                if !is_payload && variant_fields.is_empty() {
                    if args.is_empty() {
                        if let Some(value) = self.enum_constant(enum_index, name) {
                            return Ok(value);
                        }
                    }
                }
                if is_payload || !variant_fields.is_empty() {
                    if args.len() != variant_fields.len() {
                        return Err(self
                            .unsupported(&format!("the enum variant `.{name}` arguments"), span));
                    }
                    let tag = self
                        .enum_tag_name(enum_index, name)
                        .ok_or_else(|| self.unsupported("this enum variant tag", span))?;
                    let mut assigns = Vec::new();
                    for (arg, (field_name, field_ty)) in args.iter().zip(&variant_fields) {
                        let value = self.coerce_expr(arg, *field_ty)?;
                        let access =
                            format!("out.u.v_{}.f_{}", sanitize(name), sanitize(field_name));
                        if Self::enum_field_is_boxed(enum_index, *field_ty) {
                            assigns.push(format!("{{ {c_name}_field_tmp = {value}; {c_name} *boxed = malloc(sizeof *boxed); if (!boxed) abort(); *boxed = {c_name}_field_tmp; {access} = boxed; }}"));
                        } else {
                            assigns.push(format!("{access} = {value};"));
                        }
                    }
                    let helper = self.add_helper(format!("static {c_name} @H@(void) {{\n    {c_name} out; memset(&out, 0, sizeof(out));\n    out.tag = {tag};\n    {}\n    return out;\n}}\n", assigns.join(" ")));
                    return Ok(format!("{helper}()"));
                }
                Err(self.unsupported(&format!("the enum variant `.{name}`"), span))
            }
            _ => Err(self.unsupported("this variant", span)),
        }
    }

    fn coerce_expr(&mut self, expr: &Expr, expected: CType) -> Cg<String> {
        match &expr.kind {
            ExprKind::Object(fields) if matches!(expected, CType::Struct(_)) => {
                return self.struct_literal(fields, Some(expected), expr.span);
            }
            ExprKind::StructLit { fields, .. } if matches!(expected, CType::Struct(_)) => {
                return self.struct_literal(fields, Some(expected), expr.span);
            }
            ExprKind::Array(items) => {
                if expected == CType::Json {
                    let code = self.emit_array(items, None, expr.span)?;
                    let elem = match items.first() {
                        Some(first) => self.ty(first)?,
                        None => CType::Text,
                    };
                    let actual = self.intern_list(elem);
                    let encoder = self.json_encode_helper(actual)?;
                    return Ok(format!("{encoder}({code})"));
                }
                return self.emit_array(items, Some(expected), expr.span);
            }
            ExprKind::Tuple(items) => {
                if let CType::Struct(index) = expected {
                    if self.structs[index].tuple_like {
                        let fields = self.structs[index].fields.clone();
                        if fields.len() == items.len() {
                            let c_name = self.c_type_name(expected);
                            let mut parts = Vec::new();
                            for ((field_name, field_ty), item) in fields.iter().zip(items) {
                                let value = self.coerce_expr(item, *field_ty)?;
                                parts.push(format!(".{field_name} = {value}"));
                            }
                            return Ok(format!("({c_name}){{ {} }}", parts.join(", ")));
                        }
                    }
                }
                let code = self.expr(expr)?;
                let actual = self.ty(expr)?;
                return self.coerce_code_dynamic(&code, actual, expected, expr.span);
            }
            ExprKind::Variant { name, args }
                if matches!(
                    expected,
                    CType::Option(_) | CType::Result(_) | CType::Enum(_) | CType::PayloadEnum(_)
                ) =>
            {
                let args = args.clone();
                return self.variant_by_type(expected, &name.clone(), &args, expr.span);
            }
            _ => {}
        }
        let code = self.expr(expr)?;
        let actual = self.ty(expr)?;
        self.coerce_code_dynamic(&code, actual, expected, expr.span)
    }

    fn coerce_code_dynamic(
        &mut self,
        code: &str,
        actual: CType,
        expected: CType,
        span: Span,
    ) -> Cg<String> {
        if expected == CType::Json && actual != CType::Json {
            let encoder = self.json_encode_helper(actual)?;
            return Ok(format!("{encoder}({code})"));
        }
        if actual == CType::Json
            && expected != CType::Json
            && matches!(
                expected,
                CType::Int
                    | CType::Float
                    | CType::Bool
                    | CType::Text
                    | CType::Struct(_)
                    | CType::List(_)
                    | CType::TextList
                    | CType::IntList
                    | CType::Option(_)
            )
        {
            let decoder = self.json_decode_helper(expected)?;
            let temp = self.bind("dyn_value", expected);
            let init = self.default_code(expected)?;
            let c_ty = self.c_type_name(expected);
            self.line(&format!("{c_ty} {temp} = {init};"));
            self.line(&format!(
                "{{ MStr *dyn_error = NULL; (void){decoder}({code}, &{temp}, &dyn_error); }}"
            ));
            let _ = span;
            return Ok(temp);
        }
        self.convert_code(code, actual, expected)
    }

    fn default_code(&mut self, ty: CType) -> Cg<String> {
        Ok(match ty {
            CType::Number => "m_num_int(0)".into(),
            CType::Pointer => "NULL".into(),
            CType::Option(id) => format!("m_opt_{id}_none()"),
            CType::Result(id) => {
                let (_, err) = self.result_types.borrow()[id];
                let fallback = if err == CType::Unit {
                    "0".to_string()
                } else {
                    self.default_code(err)?
                };
                format!("m_res_{id}_err({fallback})")
            }
            CType::Enum(id) | CType::PayloadEnum(id) => {
                format!("(({}){{0}})", self.enums[id].c_name)
            }
            CType::Duration => "0".into(),
            CType::DateTime => "m_rt_datetime_epoch()".into(),
            CType::Json => "m_rt_json_null()".into(),
            CType::Range => "(MRange){0, 0, false}".into(),
            CType::Capability(_) => "0".into(),
            CType::Map(_)
            | CType::Set(_)
            | CType::Queue(_)
            | CType::Stack(_)
            | CType::Deque(_)
            | CType::Iterator(_)
            | CType::Regex
            | CType::File
            | CType::TextBuilder
            | CType::ArgParser
            | CType::ParsedArgs => "NULL".into(),
            CType::StructList(index) => format!("m_lstruct_{}_empty()", self.structs[index].c_name),
            CType::List(index) => format!("m_list_{index}_empty()"),
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let defaults = self.structs[index].defaults.clone();
                let mut parts = Vec::new();
                for (name, field_ty) in fields {
                    let value = match defaults.get(&name) {
                        Some(expr) => {
                            let expr = expr.clone();
                            self.literal_or_expr(&expr, Some(field_ty))?
                        }
                        None => self.default_code(field_ty)?,
                    };
                    parts.push(format!(".{name} = {value}"));
                }
                format!("({}){{ {} }}", self.structs[index].c_name, parts.join(", "))
            }
            other => self.default_value(other),
        })
    }

    fn build_global_inits(&mut self, program: &Program) -> Cg<()> {
        self.global_inits.clear();
        for item in &program.items {
            let ItemKind::GlobalVar(variable) = &item.kind else {
                continue;
            };
            let Some(global) = self.globals.get(&variable.name).cloned() else {
                continue;
            };
            let initial = match &variable.value {
                Some(value) => self.coerce_expr(value, global.ty)?,
                None => self.default_code(global.ty)?,
            };
            self.global_inits
                .push(format!("    {} = {};", global.c_name, initial));
        }
        Ok(())
    }

    fn field_chain(
        &self,
        mut code: String,
        mut ty: CType,
        segments: &[String],
        span: Span,
    ) -> Cg<(String, CType)> {
        for name in segments {
            match ty {
                CType::Struct(index) => {
                    let Some((_, field_ty)) = self.structs[index]
                        .fields
                        .iter()
                        .find(|(field, _)| field == name)
                        .cloned()
                    else {
                        return Err(self.unsupported(
                            &format!("the field `{name}` in the native backend"),
                            span,
                        ));
                    };
                    code = format!("({code}).{}", c_field_name(name));
                    ty = field_ty;
                }

                CType::Option(id) => {
                    let inner = self.option_types.borrow()[id];
                    if let CType::Struct(index) = inner {
                        if let Some((_, field_ty)) = self.structs[index]
                            .fields
                            .iter()
                            .find(|(field, _)| field == name)
                            .cloned()
                        {
                            code = format!("(m_opt_{id}_unwrap({code})).{}", c_field_name(name));
                            ty = field_ty;
                            continue;
                        }
                    }
                    return Err(self.unsupported(
                        &format!("the field `{name}` on this value in the native backend"),
                        span,
                    ));
                }
                _ => {
                    return Err(self.unsupported(
                        &format!("the field `{name}` on this value in the native backend"),
                        span,
                    ))
                }
            }
        }
        Ok((code, ty))
    }

    fn lvalue_code(&mut self, place: &Expr) -> Cg<(String, CType)> {
        match &place.kind {
            ExprKind::Path(path) if !path.is_empty() => {
                let (code, ty) = if let Some(local) = self.lookup(&path[0]) {
                    (local.c_name.clone(), local.ty)
                } else if let Some(global) = self.globals.get(&path[0]) {
                    (global.c_name.clone(), global.ty)
                } else {
                    return Err(Diagnostic::error(
                        "N001",
                        format!("unknown variable `{}`", path[0]),
                        place.span,
                    ));
                };
                return self.field_chain(code, ty, &path[1..], place.span);
            }
            ExprKind::Field { base, name } => {
                let (base_code, base_ty) = self.lvalue_or_value(base)?;
                if let CType::Struct(index) = base_ty {
                    let Some((_, field_ty)) = self.structs[index]
                        .fields
                        .iter()
                        .find(|(field, _)| field == name)
                        .cloned()
                    else {
                        return Err(self.unsupported(
                            &format!("the field `{name}` in the native backend"),
                            place.span,
                        ));
                    };
                    Ok((format!("({base_code}).{}", c_field_name(name)), field_ty))
                } else {
                    Err(self.unsupported("field assignment on this value", place.span))
                }
            }
            ExprKind::Index { base, index } => {
                let base_ty = self.ty(base)?;
                let Some((element, prefix, _, _)) = self.list_info(base_ty) else {
                    return Err(self.unsupported("index assignment on this value", place.span));
                };
                let (base_code, _) = self.lvalue_code(base)?;
                let index_code = self.coerce_expr(index, CType::Int)?;
                Ok((
                    format!("(*{prefix}_at(&({base_code}), {index_code}))"),
                    element,
                ))
            }
            _ => Err(self.unsupported("this assignment target", place.span)),
        }
    }

    fn lvalue_or_value(&mut self, expr: &Expr) -> Cg<(String, CType)> {
        match &expr.kind {
            ExprKind::Path(_) | ExprKind::Field { .. } | ExprKind::Index { .. } => {
                if let Ok(value) = self.lvalue_code(expr) {
                    return Ok(value);
                }
            }
            _ => {}
        }
        let ty = self.ty(expr)?;
        let code = self.expr(expr)?;
        Ok((code, ty))
    }

    fn resolve_type_in(&self, module: Option<usize>, ty: &TypeExpr) -> Cg<CType> {
        if let TypeKind::Path { path, args } = &ty.kind {
            if args.is_empty() && path.len() == 1 {
                if let Some(concrete) = self.type_subst.get(&path[0]) {
                    return Ok(*concrete);
                }
            }
        }
        match &ty.kind {
            TypeKind::Tuple(elements) => {
                let mut concrete = Vec::new();
                for element in elements {
                    let ty = self.resolve_type_in(module, element)?;
                    if ty == CType::Unit {
                        return Err(self.unsupported("a `Unit` tuple element", element.span));
                    }
                    concrete.push(ty);
                }
                if let Some(index) = self.find_tuple_struct(&concrete) {
                    return Ok(CType::Struct(index));
                }
                Err(self.unsupported("this tuple type in the native backend", ty.span))
            }
            TypeKind::Path { path, args } if args.is_empty() => {
                match path.last().map(String::as_str) {
                    Some("Int") | Some("Integer") => Ok(CType::Int),
                    Some("Float") | Some("Double") => Ok(CType::Float),
                    Some("Bool") | Some("Boolean") => Ok(CType::Bool),
                    Some("Text") | Some("String") => Ok(CType::Text),
                    Some("Number") => Ok(CType::Number),
                    Some("Any") => Ok(CType::Pointer),
                    Some("Unit") => Ok(CType::Unit),
                    Some("Char") => Ok(CType::Int),
                    Some("Bytes") => Ok(CType::IntList),
                    Some("Duration") => Ok(CType::Duration),
                    Some("DateTime") => Ok(CType::DateTime),
                    Some("Json") => Ok(CType::Json),
                    Some("Regex") => Ok(CType::Regex),
                    Some("File")
                    | Some("Reader")
                    | Some("Writer")
                    | Some("BufferedReader")
                    | Some("BufferedWriter") => Ok(CType::File),
                    Some("TextBuilder") => Ok(CType::TextBuilder),
                    Some("ArgParser") => Ok(CType::ArgParser),
                    Some("ParsedArgs") => Ok(CType::ParsedArgs),
                    Some("Range") => Ok(CType::Range),
                    Some("Fs") => Ok(CType::Capability(CapKind::Fs)),
                    Some("Assets") => Ok(CType::Capability(CapKind::Assets)),
                    Some("Args") => Ok(CType::Capability(CapKind::Args)),
                    Some("Env") => Ok(CType::Capability(CapKind::Env)),
                    Some("System") => Ok(CType::Capability(CapKind::System)),
                    Some("Clock") => Ok(CType::Capability(CapKind::Clock)),
                    Some("Stdin") => Ok(CType::Capability(CapKind::Stdin)),
                    Some("Stdout") => Ok(CType::Capability(CapKind::Stdout)),
                    Some("Stderr") => Ok(CType::Capability(CapKind::Stderr)),
                    Some(_) => {
                        if let Some(index) = self.resolve_struct_in(module, path) {
                            Ok(CType::Struct(index))
                        } else if let Some(ty) = self.resolve_alias_in(module, path) {
                            Ok(ty)
                        } else if let Some(index) = self.resolve_enum_in(module, path) {
                            Ok(self.enum_ctype(index))
                        } else {
                            Err(self.unsupported(
                                &format!("the type `{}` in the native backend", path.join(".")),
                                ty.span,
                            ))
                        }
                    }
                    None => Err(self.unsupported("an empty type path", ty.span)),
                }
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "List") && args.len() == 1 =>
            {
                let element = self.resolve_type_in(module, &args[0])?;
                if element == CType::Unit {
                    return Err(
                        self.unsupported("this list element type in the native backend", ty.span)
                    );
                }
                Ok(self.intern_list(element))
            }
            TypeKind::Array(inner, _) => {
                let element = self.resolve_type_in(module, inner)?;
                if element == CType::Unit {
                    return Err(
                        self.unsupported("this array element type in the native backend", ty.span)
                    );
                }
                Ok(self.intern_list(element))
            }
            TypeKind::Option(inner) => {
                let inner = self.resolve_type_in(module, inner)?;
                Ok(CType::Option(self.option_type(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Map") && args.len() == 2 =>
            {
                let key = self.resolve_type_in(module, &args[0])?;
                let value = self.resolve_type_in(module, &args[1])?;
                Ok(CType::Map(self.intern_map(key, value)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Set") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Set(self.intern_elem(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Queue") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Queue(self.intern_elem(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Stack") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Stack(self.intern_elem(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Deque") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Deque(self.intern_elem(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Iterator") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Iterator(self.intern_elem(inner)))
            }
            TypeKind::Map(key, value) => {
                let key = self.resolve_type_in(module, key)?;
                let value = self.resolve_type_in(module, value)?;
                Ok(CType::Map(self.intern_map(key, value)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Option") && args.len() == 1 =>
            {
                let inner = self.resolve_type_in(module, &args[0])?;
                Ok(CType::Option(self.option_type(inner)))
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Result") && args.len() == 2 =>
            {
                let ok = self.resolve_type_in(module, &args[0])?;
                let err = self.resolve_type_in(module, &args[1])?;
                Ok(CType::Result(self.result_type(ok, err)))
            }
            TypeKind::Function {
                params,
                ret,
                throws,
            } => {
                if !throws.is_empty() {
                    return Err(
                        self.unsupported("throwing function types in the native backend", ty.span)
                    );
                }
                let params = params
                    .iter()
                    .map(|param| self.resolve_type_in(module, param))
                    .collect::<Cg<Vec<_>>>()?;
                if params.contains(&CType::Unit) {
                    return Err(self.unsupported("`Unit` parameters", ty.span));
                }
                let ret = self.resolve_type_in(module, ret)?;
                Ok(CType::Function(self.intern_fn_type(params, ret)))
            }
            TypeKind::Read(inner) | TypeKind::Write(inner) => self.resolve_type_in(module, inner),
            TypeKind::Path { path, args } if !args.is_empty() => {
                let name = path.last().map(String::as_str).unwrap_or("");
                if !self.generic_structs.contains_key(name) {
                    return Err(self.unsupported(
                        &format!(
                            "the generic type `{}` in the native backend",
                            path.join(".")
                        ),
                        ty.span,
                    ));
                }
                let mut concrete = Vec::new();
                for arg in args {
                    concrete.push(self.resolve_type_in(module, arg)?);
                }
                let key = self.generic_instance_key(name, &concrete);
                if let Some(index) = self.generic_struct_instances.get(&key) {
                    Ok(CType::Struct(*index))
                } else {
                    Err(self.unsupported(
                        &format!("the generic instance `{key}` in the native backend"),
                        ty.span,
                    ))
                }
            }
            _ => Err(self.unsupported("this type in the native backend", ty.span)),
        }
    }

    fn literal_type(&self, expr: &Expr) -> Cg<CType> {
        Ok(match &expr.kind {
            ExprKind::Int(_) => CType::Int,
            ExprKind::Float(_) => CType::Float,
            ExprKind::Bool(_) => CType::Bool,
            ExprKind::Text(_) => CType::Text,
            _ => return Err(self.unsupported("this constant value", expr.span)),
        })
    }

    fn compile_function(&mut self, function: &FnDecl, signature: &FnSig) -> Cg<String> {
        let saved_out = std::mem::take(&mut self.out);
        let saved_indent = self.indent;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_counter = self.counter;
        let saved_closures = self.closures.len();
        self.indent = 0;
        self.counter = 0;
        let result = self.emit_function(function, signature);
        let body = std::mem::replace(&mut self.out, saved_out);
        self.indent = saved_indent;
        self.scopes = saved_scopes;
        self.defers = saved_defers;
        self.counter = saved_counter;
        if result.is_err() {
            self.closures.truncate(saved_closures);
        }
        result.map(|()| body)
    }

    fn emit_function(&mut self, function: &FnDecl, signature: &FnSig) -> Cg<()> {
        self.scopes.push(HashMap::new());
        let mut params = Vec::new();
        for (index, (ty, param)) in signature.params.iter().zip(&function.params).enumerate() {
            if index == 0 && signature.mut_self {
                self.counter += 1;
                let pointer = format!("mv_self_{}", self.counter);
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(
                        param.name.clone(),
                        Local {
                            c_name: format!("(*{pointer})"),
                            ty: *ty,
                        },
                    );
                }
                params.push(format!("{} *{}", self.c_type_name(*ty), pointer));
            } else {
                let name = self.bind(&param.name, *ty);
                params.push(format!("{} {}", self.c_type_name(*ty), name));
            }
        }
        let params = if params.is_empty() {
            "void".into()
        } else {
            params.join(", ")
        };
        self.line(&format!(
            "static {} {}({params}) {{",
            self.c_type_name(signature.ret),
            signature.c_name
        ));
        self.indent += 1;
        let ret = signature.ret;
        self.return_types.push(ret);
        self.defers.push(Vec::new());
        let result = match &function.body {
            FnBody::Block(block) => self.emit_block_contents(block, ret),
            FnBody::Expr(expr) => {
                if ret == CType::Unit {
                    let value = self.expr(expr)?;
                    self.line(&format!("(void)({value});"));
                } else {
                    let value = self.coerce_expr(expr, ret)?;
                    self.line(&format!("return {value};"));
                }
                Ok(())
            }
        };
        if result.is_ok() {
            self.emit_current_defers()?;
        }
        self.defers.pop();
        self.return_types.pop();
        result?;
        self.scopes.pop();
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    fn emit_current_defers(&mut self) -> Cg<()> {
        let Some(frame) = self.defers.last().cloned() else {
            return Ok(());
        };
        for block in frame.into_iter().rev() {
            self.emit_scoped_block(&block, CType::Unit)?;
        }
        Ok(())
    }

    fn emit_all_defers_for_return(&mut self) -> Cg<()> {
        let frames: Vec<Vec<Block>> = self.defers.clone();
        for frame in frames.into_iter().rev() {
            for block in frame.into_iter().rev() {
                self.emit_scoped_block(&block, CType::Unit)?;
            }
        }
        Ok(())
    }

    fn emit_block(&mut self, block: &Block, ret: CType) -> Cg<()> {
        self.line("{");
        self.indent += 1;
        self.scopes.push(HashMap::new());
        self.defers.push(Vec::new());
        let result = self.emit_block_contents(block, ret);
        if result.is_ok() {
            if let Err(error) = self.emit_current_defers() {
                self.defers.pop();
                self.scopes.pop();
                return Err(error);
            }
        }
        self.defers.pop();
        result?;
        self.scopes.pop();
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    fn emit_block_contents(&mut self, block: &Block, ret: CType) -> Cg<()> {
        for statement in &block.statements {
            self.statement(statement, ret)?;
        }
        if let Some(tail) = &block.tail {
            let is_statement = matches!(
                tail.kind,
                ExprKind::Return(_)
                    | ExprKind::Break { .. }
                    | ExprKind::Continue { .. }
                    | ExprKind::Throw(_)
                    | ExprKind::While { .. }
                    | ExprKind::For { .. }
                    | ExprKind::Loop { .. }
                    | ExprKind::Match { .. }
            );
            let is_control = matches!(tail.kind, ExprKind::If { .. });
            if is_statement {
                self.expr_statement(tail, ret)?;
                return Ok(());
            }
            if is_control {
                if ret == CType::Unit {
                    self.expr_statement(tail, ret)?;
                    return Ok(());
                }
                return Err(self.unsupported(
                    "an `if` used as a block value in the native backend",
                    tail.span,
                ));
            }
            if ret == CType::Unit {
                let value = self.expr(tail)?;
                self.line(&format!("(void)({value});"));
            } else {
                let value = self.coerce_expr(tail, ret)?;
                self.line(&format!("return {value};"));
            }
        }
        Ok(())
    }

    fn statement(&mut self, statement: &Stmt, ret: CType) -> Cg<()> {
        match &statement.kind {
            StmtKind::Let {
                pattern, ty, value, ..
            } => {
                if let PatternKind::Tuple(patterns) = &pattern.kind {
                    let declared = match ty {
                        Some(ty) => Some(self.resolve_type(ty)?),
                        None => None,
                    };
                    let value_ty = match declared {
                        Some(ty) => ty,
                        None => self.ty(value)?,
                    };
                    let CType::Struct(index) = value_ty else {
                        return Err(self.unsupported(
                            "destructuring this tuple in the native backend",
                            pattern.span,
                        ));
                    };
                    let value_code = self.coerce_expr(value, value_ty)?;
                    self.counter += 1;
                    let temp = format!("mv_pat_{}", self.counter);
                    self.line(&format!(
                        "{} {temp} = {value_code};",
                        self.c_type_name(value_ty)
                    ));
                    let fields = self.structs[index].fields.clone();
                    for (position, sub) in patterns.iter().enumerate() {
                        match &sub.kind {
                            PatternKind::Binding { name, sub: None } => {
                                let Some((_, field_ty)) = fields.get(position).cloned() else {
                                    return Err(
                                        self.unsupported("this destructuring pattern", sub.span)
                                    );
                                };
                                let c_name = self.bind(name, field_ty);
                                self.line(&format!(
                                    "{} {} = ({temp}).f{position};",
                                    self.c_type_name(field_ty),
                                    c_name
                                ));
                            }
                            PatternKind::Wildcard => {}
                            _ => {
                                return Err(self.unsupported("this destructuring pattern", sub.span))
                            }
                        }
                    }
                    return Ok(());
                }
                if let PatternKind::Struct { path, fields, .. } = &pattern.kind {
                    let Some(index) = self.resolve_struct_in(self.current_module, path) else {
                        return Err(self.unsupported(
                            "destructuring this struct in the native backend",
                            pattern.span,
                        ));
                    };
                    let value_ty = CType::Struct(index);
                    let value_code = self.coerce_expr(value, value_ty)?;
                    self.counter += 1;
                    let temp = format!("mv_pat_{}", self.counter);
                    self.line(&format!(
                        "{} {temp} = {value_code};",
                        self.c_type_name(value_ty)
                    ));
                    let struct_fields = self.structs[index].fields.clone();
                    for (field_name, sub) in fields {
                        match &sub.kind {
                            PatternKind::Binding { name, sub: None } => {
                                let Some((_, field_ty)) = struct_fields
                                    .iter()
                                    .find(|(candidate, _)| candidate == field_name)
                                    .cloned()
                                else {
                                    return Err(self.unsupported(
                                        &format!("the field `{field_name}` in this pattern"),
                                        sub.span,
                                    ));
                                };
                                let c_name = self.bind(name, field_ty);
                                self.line(&format!(
                                    "{} {} = ({temp}).{};",
                                    self.c_type_name(field_ty),
                                    c_name,
                                    c_field_name(field_name)
                                ));
                            }
                            PatternKind::Wildcard => {}
                            _ => {
                                return Err(self.unsupported("this destructuring pattern", sub.span))
                            }
                        }
                    }
                    return Ok(());
                }
                let binding = match &pattern.kind {
                    PatternKind::Binding { name, sub: None } => name,
                    PatternKind::Wildcard => {
                        let value = self.expr(value)?;
                        self.line(&format!("(void)({value});"));
                        return Ok(());
                    }
                    _ => {
                        return Err(self.unsupported(
                            "destructuring `let` in the native backend",
                            pattern.span,
                        ))
                    }
                };
                let declared = match ty {
                    Some(ty) => Some(self.resolve_type(ty)?),
                    None => None,
                };
                let (value_code, ty) = match declared {
                    Some(declared) => {
                        let code = self.coerce_expr(value, declared)?;
                        (code, declared)
                    }
                    None => {
                        let value_ty = match &value.kind {
                            ExprKind::Array(_) => self.ty(value)?,
                            _ => self.ty(value)?,
                        };
                        let code = self.expr_expected(value, Some(value_ty))?;
                        (code, value_ty)
                    }
                };
                if ty == CType::Unit {
                    return Err(self.unsupported("a `Unit` binding", value.span));
                }
                let name = self.bind(binding, ty);
                self.line(&format!(
                    "{} {} = {};",
                    self.c_type_name(ty),
                    name,
                    value_code
                ));
            }
            StmtKind::Var {
                name,
                ty,
                value,
                name_span,
            } => {
                let declared = match ty {
                    Some(ty) => Some(self.resolve_type(ty)?),
                    None => None,
                };
                let ty = match declared {
                    Some(declared) => declared,
                    None => match value {
                        Some(value) => self.ty(value)?,
                        None => {
                            return Err(self.unsupported(
                                "an untyped `var` without a value in the native backend",
                                *name_span,
                            ))
                        }
                    },
                };
                if ty == CType::Unit {
                    return Err(self.unsupported("a `Unit` variable", *name_span));
                }
                let initial = match value {
                    Some(value) => self.coerce_expr(value, ty)?,
                    None => self.default_code(ty)?,
                };
                let c_name = self.bind(name, ty);
                self.line(&format!(
                    "{} {} = {};",
                    self.c_type_name(ty),
                    c_name,
                    initial
                ));
            }
            StmtKind::Assign { place, op, value } => {
                if let ExprKind::Index { base, index } = &place.kind {
                    if let CType::Map(id) = self.ty(base)? {
                        let (key_ty, value_ty) = self.map_types.borrow()[id];
                        let key = self.coerce_expr(index, key_ty)?;
                        let base_code = self.expr(base)?;
                        let setter = self.map_set_helper(id)?;
                        let new_value = match op {
                            AssignOp::Assign => self.coerce_expr(value, value_ty)?,
                            _ => {
                                let lookup = self.map_lookup_helper(id)?;
                                let opt = self.option_type(value_ty);
                                let current =
                                    format!("m_opt_{opt}_unwrap({lookup}({base_code}, {key}))");
                                let right = self.coerce_expr(value, value_ty)?;
                                self.binary_from_codes(*op, &current, &right, value_ty, place.span)?
                            }
                        };
                        self.line(&format!("{setter}({base_code}, {key}, {new_value});"));
                        return Ok(());
                    }
                }
                let (current, ty) = self.lvalue_code(place)?;
                let value_code = match op {
                    AssignOp::Assign => self.coerce_expr(value, ty)?,
                    AssignOp::Add
                    | AssignOp::Sub
                    | AssignOp::Mul
                    | AssignOp::Div
                    | AssignOp::Rem
                        if matches!(
                            ty,
                            CType::Int | CType::Float | CType::Number | CType::Text
                        ) =>
                    {
                        self.coerce_expr(value, ty)?
                    }
                    AssignOp::BitAnd
                    | AssignOp::BitOr
                    | AssignOp::BitXor
                    | AssignOp::Shl
                    | AssignOp::Shr
                        if ty == CType::Int =>
                    {
                        self.coerce_expr(value, CType::Int)?
                    }
                    _ => self.expr(value)?,
                };
                match op {
                    AssignOp::Assign => {
                        self.line(&format!("{} = {};", current, value_code));
                    }
                    AssignOp::Add if ty == CType::Int => {
                        self.line(&format!(
                            "{} = m_add_int({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Sub if ty == CType::Int => {
                        self.line(&format!(
                            "{} = m_sub_int({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Mul if ty == CType::Int => {
                        self.line(&format!(
                            "{} = m_mul_int({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Div if ty == CType::Int => {
                        self.line(&format!(
                            "{} = m_div_int({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Rem if ty == CType::Int => {
                        self.line(&format!(
                            "{} = m_rem_int({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Add if ty == CType::Float => {
                        self.line(&format!("{} = ({} + {});", current, current, value_code));
                    }
                    AssignOp::Sub if ty == CType::Float => {
                        self.line(&format!("{} = ({} - {});", current, current, value_code));
                    }
                    AssignOp::Mul if ty == CType::Float => {
                        self.line(&format!("{} = ({} * {});", current, current, value_code));
                    }
                    AssignOp::Div if ty == CType::Float => {
                        self.line(&format!("{} = ({} / {});", current, current, value_code));
                    }
                    AssignOp::Add if ty == CType::Number => {
                        self.line(&format!(
                            "{} = m_num_add({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Sub if ty == CType::Number => {
                        self.line(&format!(
                            "{} = m_num_sub({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Mul if ty == CType::Number => {
                        self.line(&format!(
                            "{} = m_num_mul({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Div if ty == CType::Number => {
                        self.line(&format!(
                            "{} = m_num_div({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Rem if ty == CType::Number => {
                        self.line(&format!(
                            "{} = m_num_rem({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::Add if ty == CType::Text => {
                        self.line(&format!(
                            "{} = m_concat({}, {});",
                            current, current, value_code
                        ));
                    }
                    AssignOp::BitAnd
                    | AssignOp::BitOr
                    | AssignOp::BitXor
                    | AssignOp::Shl
                    | AssignOp::Shr
                        if ty == CType::Int =>
                    {
                        let operator = match op {
                            AssignOp::BitAnd => "&",
                            AssignOp::BitOr => "|",
                            AssignOp::BitXor => "^",
                            AssignOp::Shl => "<<",
                            AssignOp::Shr => ">>",
                            _ => unreachable!(),
                        };
                        self.line(&format!(
                            "{} = ({} {} {});",
                            current, current, operator, value_code
                        ));
                    }
                    _ => {
                        return Err(self.unsupported(
                            "this compound assignment in the native backend",
                            statement.span,
                        ))
                    }
                }
            }
            StmtKind::Expr(expr) => self.expr_statement(expr, ret)?,
            StmtKind::Throw(value) => {
                let ty = self.ty(value)?;
                let code = self.expr(value)?;
                let statement = self.raise_statement(ty, &code);
                self.line(&statement);
            }
            StmtKind::Return(value) => {
                let ret = self.return_types.last().copied().unwrap_or(ret);
                let code = match (value, ret) {
                    (Some(value), CType::Unit) => {
                        let code = self.expr(value)?;
                        Some(format!("(void)({code});"))
                    }
                    (Some(value), _) => Some(format!("return {};", self.coerce_expr(value, ret)?)),
                    (None, CType::Unit) => Some("return;".to_string()),
                    (None, _) => {
                        return Err(self.unsupported(
                            "a bare `return` in a function that returns a value",
                            statement.span,
                        ))
                    }
                };
                self.emit_all_defers_for_return()?;
                if let Some(code) = code {
                    self.line(&code);
                }
            }
            StmtKind::Break { label: None, .. } => self.line("break;"),
            StmtKind::Continue { label: None } => {
                if let Some(Some(step)) = self.continue_steps.last() {
                    let step = step.clone();
                    self.line(&step);
                }
                self.line("continue;");
            }
            StmtKind::Break { label: Some(_), .. } | StmtKind::Continue { label: Some(_) } => {
                return Err(self.unsupported("labelled loops in the native backend", statement.span))
            }
            StmtKind::Scope { block } => self.emit_block(block, ret)?,
            StmtKind::Defer(block) => {
                if let Some(frame) = self.defers.last_mut() {
                    frame.push(block.clone());
                } else {
                    return Err(self.unsupported("`defer` outside a function", statement.span));
                }
            }
            StmtKind::Region { .. } => {
                return Err(self.unsupported("regions in the native backend", statement.span))
            }
            StmtKind::Item(_) => {
                return Err(self.unsupported("nested items in the native backend", statement.span))
            }
            StmtKind::Throw(_) => {
                return Err(self.unsupported("`throw` in the native backend", statement.span))
            }
        }
        Ok(())
    }

    fn expr_statement(&mut self, expr: &Expr, ret: CType) -> Cg<()> {
        match &expr.kind {
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let condition = self.expr(cond)?;
                self.line(&format!("if ({condition}) {{"));
                self.emit_scoped_block(then_block, ret)?;
                self.emit_else(else_branch.as_deref(), ret)?;
                return Ok(());
            }
            ExprKind::While { label, cond, body } => {
                if label.is_some() {
                    return Err(self.unsupported("labelled loops in the native backend", expr.span));
                }
                let condition = self.expr(cond)?;
                self.line(&format!("while ({condition}) {{"));
                self.continue_steps.push(None);
                let result = self.emit_scoped_block(body, CType::Unit);
                self.continue_steps.pop();
                result?;
                self.line("}");
                return Ok(());
            }
            ExprKind::Loop { label, block } => {
                if label.is_some() {
                    return Err(self.unsupported("labelled loops in the native backend", expr.span));
                }
                self.line("for (;;) {");
                self.continue_steps.push(None);
                let result = self.emit_scoped_block(block, CType::Unit);
                self.continue_steps.pop();
                result?;
                self.line("}");
                return Ok(());
            }
            ExprKind::For { .. } => {
                self.emit_for(expr, ret)?;
                return Ok(());
            }
            ExprKind::Match { scrutinee, arms } => {
                self.emit_match(scrutinee, arms, ret, expr.span)?;
                return Ok(());
            }
            ExprKind::Throw(value) => {
                let ty = self.ty(value)?;
                let code = self.expr(value)?;
                let statement = self.raise_statement(ty, &code);
                self.line(&statement);
                return Ok(());
            }
            ExprKind::Return(value) => {
                let return_ty = self.return_types.last().copied().unwrap_or(ret);
                let code = match (value.as_deref(), return_ty) {
                    (Some(value), CType::Unit) => {
                        let code = self.expr(value)?;
                        Some(format!("(void)({code});"))
                    }
                    (Some(value), _) => {
                        Some(format!("return {};", self.coerce_expr(value, return_ty)?))
                    }
                    (None, CType::Unit) => Some("return;".to_string()),
                    (None, _) => {
                        return Err(self.unsupported(
                            "a bare `return` in a function that returns a value",
                            expr.span,
                        ))
                    }
                };
                self.emit_all_defers_for_return()?;
                if let Some(code) = code {
                    self.line(&code);
                }
                return Ok(());
            }
            ExprKind::Break { label: None, .. } => {
                self.line("break;");
                return Ok(());
            }
            ExprKind::Continue { label: None } => {
                if let Some(Some(step)) = self.continue_steps.last() {
                    let step = step.clone();
                    self.line(&step);
                }
                self.line("continue;");
                return Ok(());
            }
            ExprKind::Break { label: Some(_), .. } | ExprKind::Continue { label: Some(_) } => {
                return Err(self.unsupported("labelled loops in the native backend", expr.span))
            }
            ExprKind::Block(block) => {
                self.emit_scoped_block(block, ret)?;
                return Ok(());
            }
            _ => {}
        }
        let ty = self.ty(expr)?;
        let code = self.expr(expr)?;
        if ty == CType::Unit {
            self.line(&format!("{code};"));
        } else {
            self.line(&format!("(void)({code});"));
        }
        Ok(())
    }

    fn emit_scoped_block(&mut self, block: &Block, ret: CType) -> Cg<()> {
        self.indent += 1;
        self.scopes.push(HashMap::new());
        self.defers.push(Vec::new());
        let result = self.emit_block_contents(block, ret);
        if result.is_ok() {
            if let Err(error) = self.emit_current_defers() {
                self.defers.pop();
                self.scopes.pop();
                self.indent -= 1;
                return Err(error);
            }
        }
        self.defers.pop();
        result?;
        self.scopes.pop();
        self.indent -= 1;
        Ok(())
    }

    fn emit_else(&mut self, branch: Option<&Expr>, ret: CType) -> Cg<()> {
        match branch {
            None => {
                self.line("}");
                Ok(())
            }
            Some(Expr {
                kind:
                    ExprKind::If {
                        cond,
                        then_block,
                        else_branch,
                    },
                ..
            }) => {
                let condition = self.expr(cond)?;
                self.trim_newline();
                self.out
                    .push_str(&format!(" }} else if ({condition}) {{\n"));
                self.emit_scoped_block(then_block, ret)?;
                self.emit_else(else_branch.as_deref(), ret)
            }
            Some(Expr {
                kind: ExprKind::Block(block),
                ..
            }) => {
                self.trim_newline();
                self.out.push_str(" } else {\n");
                self.emit_scoped_block(block, ret)?;
                self.line("}");
                Ok(())
            }
            Some(other) => {
                self.trim_newline();
                self.out.push_str(" } else {\n");
                self.indent += 1;
                let code = self.expr(other)?;
                if self.ty(other)? == CType::Unit {
                    self.line(&format!("{code};"));
                } else {
                    self.line(&format!("(void)({code});"));
                }
                self.indent -= 1;
                self.line("}");
                Ok(())
            }
        }
    }

    fn emit_for(&mut self, expr: &Expr, ret: CType) -> Cg<()> {
        let ExprKind::For {
            label,
            mutable,
            pattern,
            iter,
            body,
        } = &expr.kind
        else {
            unreachable!()
        };
        if label.is_some() {
            return Err(self.unsupported("labelled loops in the native backend", expr.span));
        }
        let (name, sub_none) = match &pattern.kind {
            PatternKind::Binding { name, sub: None } => (name.clone(), true),
            PatternKind::Tuple(_) => (String::new(), false),
            _ => {
                return Err(
                    self.unsupported("this `for` pattern in the native backend", pattern.span)
                )
            }
        };
        let name = &name;
        let _ = sub_none;
        if let ExprKind::Range {
            start,
            end,
            inclusive,
        } = &iter.kind
        {
            let start_code = self.expr(start)?;
            let end_code = self.expr(end)?;
            self.scopes.push(HashMap::new());
            let start_name = self.bind(&format!("{name}_start"), CType::Int);
            let end_name = self.bind(&format!("{name}_end"), CType::Int);
            let index = self.bind(name, CType::Int);
            self.line(&format!("int64_t {start_name} = {start_code};"));
            self.line(&format!("int64_t {end_name} = {end_code};"));
            let compare = if *inclusive { "<=" } else { "<" };
            self.line(&format!(
                "for (int64_t {index} = {start_name}; {index} {compare} {end_name}; {index} = m_add_int({index}, 1)) {{"
            ));
            self.continue_steps.push(None);
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.scopes.pop();
            self.line("}");
            return Ok(());
        }
        // Maps and `map.sorted()` iterate key/value entries.
        let mut map_iter: Option<(Expr, bool)> = None;
        if let ExprKind::Path(_) = &iter.kind {
            if let Ok(CType::Map(_)) = self.ty(iter) {
                map_iter = Some(((**iter).clone(), false));
            }
        }
        if let ExprKind::MethodCall {
            receiver,
            name,
            args: margs,
            ..
        } = &iter.kind
        {
            if name == "sorted" && margs.is_empty() {
                if let Ok(CType::Map(_)) = self.ty(receiver) {
                    map_iter = Some(((**receiver).clone(), true));
                }
            }
        }
        if let Some((map_expr, sorted)) = map_iter {
            let CType::Map(id) = self.ty(&map_expr)? else {
                unreachable!()
            };
            let (key_ty, value_ty) = self.map_types.borrow()[id];
            let key_c = self.c_type_name(key_ty);
            let value_c = self.c_type_name(value_ty);
            let map_code = self.expr(&map_expr)?;
            self.counter += 1;
            let count = format!("mv_mc_{}", self.counter);
            let keys = format!("mv_mk_{}", self.counter);
            let vals = format!("mv_mv_{}", self.counter);
            self.line(&format!(
                "size_t {count} = (size_t)m_rt_map_len({map_code});"
            ));
            self.line(&format!(
                "{key_c} *{keys} = ({key_c} *)malloc(({count} ? {count} : 1) * sizeof({key_c}));"
            ));
            self.line(&format!("{value_c} *{vals} = ({value_c} *)malloc(({count} ? {count} : 1) * sizeof({value_c}));"));
            self.line(&format!("for (size_t mv_i = 0; mv_i < {count}; mv_i++) {{ {keys}[mv_i] = *({key_c} const *)m_rt_map_key_at({map_code}, mv_i); {vals}[mv_i] = *({value_c} const *)m_rt_map_value_at({map_code}, mv_i); }}"));
            if sorted {
                let gt = self.order_gt(
                    key_ty,
                    &format!("{keys}[mv_j - 1]"),
                    &format!("{keys}[mv_j]"),
                );
                self.line(&format!("for (size_t mv_i = 1; mv_i < {count}; mv_i++) {{ size_t mv_j = mv_i; while (mv_j > 0 && ({gt})) {{ {key_c} tk = {keys}[mv_j - 1]; {keys}[mv_j - 1] = {keys}[mv_j]; {keys}[mv_j] = tk; {value_c} tv = {vals}[mv_j - 1]; {vals}[mv_j - 1] = {vals}[mv_j]; {vals}[mv_j] = tv; mv_j--; }} }}"));
            }
            self.scopes.push(HashMap::new());
            let mut bindings: Vec<(String, CType)> = Vec::new();
            match &pattern.kind {
                PatternKind::Tuple(patterns) if patterns.len() == 2 => {
                    for (pos, sub) in patterns.iter().enumerate() {
                        if let PatternKind::Binding {
                            name: bname,
                            sub: None,
                        } = &sub.kind
                        {
                            bindings
                                .push((bname.clone(), if pos == 0 { key_ty } else { value_ty }));
                        } else if !matches!(sub.kind, PatternKind::Wildcard) {
                            return Err(self.unsupported("this map iteration pattern", sub.span));
                        }
                    }
                }
                PatternKind::Binding {
                    name: bname,
                    sub: None,
                } => {
                    bindings.push((bname.clone(), key_ty));
                }
                _ => return Err(self.unsupported("this map iteration pattern", pattern.span)),
            }
            let idx = self.bind(&format!("{name}_idx"), CType::Int);
            self.line(&format!(
                "for (size_t {idx} = 0; {idx} < {count}; {idx}++) {{"
            ));
            self.indent += 1;
            let mut pair_pos = 0;
            if let PatternKind::Tuple(patterns) = &pattern.kind {
                for sub in patterns {
                    if let PatternKind::Binding { name: bname, .. } = &sub.kind {
                        let ty = if pair_pos == 0 { key_ty } else { value_ty };
                        let arr = if pair_pos == 0 { &keys } else { &vals };
                        let c_name = self.bind(bname, ty);
                        self.line(&format!(
                            "{} {} = {}[{idx}];",
                            self.c_type_name(ty),
                            c_name,
                            arr
                        ));
                    }
                    pair_pos += 1;
                }
                // Source order is key then value; handle reversed by checking names.
                if patterns.first().and_then(|p| match &p.kind {
                    PatternKind::Binding { name, .. } => Some(name.as_str()),
                    _ => None,
                }) == Some(name.as_str())
                {
                    // already bound in source order
                }
            } else {
                let c_name = self.bind(name, key_ty);
                self.line(&format!(
                    "{} {} = {}[{idx}];",
                    self.c_type_name(key_ty),
                    c_name,
                    keys
                ));
            }
            self.continue_steps.push(None);
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.scopes.pop();
            self.indent -= 1;
            self.line("}");
            self.line(&format!("free({keys}); free({vals});"));
            return Ok(());
        }
        let iter_ty = self.ty(iter)?;
        let loop_name = match &pattern.kind {
            PatternKind::Binding { name, sub: None } => Some(name.clone()),
            _ => None,
        };
        if let CType::Set(id) = iter_ty {
            let elem = self.elem_types.borrow()[id];
            let elem_c = self.c_type_name(elem);
            let set_code = self.expr(iter)?;
            let count = format!("mv_sc_{}", {
                let old = self.counter;
                self.counter += 1;
                old
            });
            self.line(&format!(
                "size_t {count} = (size_t)m_rt_set_len({set_code});"
            ));
            self.scopes.push(HashMap::new());
            let idx = self.bind(&format!("{name}_idx"), CType::Int);
            self.line(&format!(
                "for (size_t {idx} = 0; {idx} < {count}; {idx}++) {{"
            ));
            self.indent += 1;
            let c_name = self.bind(loop_name.as_deref().unwrap_or("_item"), elem);
            self.line(&format!(
                "{elem_c} {c_name} = *({elem_c} const *)m_rt_set_item_at({set_code}, {idx});"
            ));
            self.continue_steps.push(None);
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.scopes.pop();
            self.indent -= 1;
            self.line("}");
            return Ok(());
        }
        if let CType::Queue(id) | CType::Stack(id) | CType::Deque(id) = iter_ty {
            let elem = self.elem_types.borrow()[id];
            let elem_c = self.c_type_name(elem);
            let deque_code = self.expr(iter)?;
            let count = format!("mv_dc_{}", {
                let old = self.counter;
                self.counter += 1;
                old
            });
            self.line(&format!(
                "size_t {count} = (size_t)m_rt_deque_len({deque_code});"
            ));
            self.scopes.push(HashMap::new());
            let idx = self.bind(&format!("{name}_idx"), CType::Int);
            self.line(&format!(
                "for (size_t {idx} = 0; {idx} < {count}; {idx}++) {{"
            ));
            self.indent += 1;
            let c_name = self.bind(loop_name.as_deref().unwrap_or("_item"), elem);
            self.line(&format!(
                "{elem_c} {c_name} = *({elem_c} const *)m_rt_deque_at({deque_code}, {idx});"
            ));
            self.continue_steps.push(None);
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.scopes.pop();
            self.indent -= 1;
            self.line("}");
            return Ok(());
        }
        if let CType::Iterator(id) = iter_ty {
            let elem = self.elem_types.borrow()[id];
            let elem_c = self.c_type_name(elem);
            let iter_code = self.expr(iter)?;
            self.scopes.push(HashMap::new());
            self.line("{");
            self.indent += 1;
            let iter_var = self.bind("iter_loop", iter_ty);
            self.line(&format!("miter_{id} *{iter_var} = {iter_code};"));
            let item_var = self.bind(loop_name.as_deref().unwrap_or("_item"), elem);
            self.line(&format!("{elem_c} {item_var};"));
            self.line(&format!(
                "while (m_rt_iter_next({iter_var}, &{item_var})) {{"
            ));
            self.indent += 1;
            self.continue_steps.push(None);
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.indent -= 1;
            self.line("}");
            self.indent -= 1;
            self.line("}");
            self.scopes.pop();
            return Ok(());
        }
        let Some((item_ty, _, _, _)) = self.list_info(iter_ty) else {
            return Err(
                self.unsupported("iterating over this value in the native backend", iter.span)
            );
        };
        let list_code = if *mutable {
            self.lvalue_code(iter)?.0
        } else {
            let expr_code = self.expr(iter)?;
            self.counter += 1;
            let temp = format!("mv_iter_{}", self.counter);
            self.line(&format!(
                "{} {} = {};",
                self.c_type_name(iter_ty),
                temp,
                expr_code
            ));
            temp
        };
        self.scopes.push(HashMap::new());
        let idx_name = format!("mv_for_idx_{}", self.counter + 1);
        self.counter += 1;
        let removed_name = format!("mv_for_removed_{}", self.counter + 1);
        self.counter += 1;
        self.line(&format!(
            "for (size_t {idx_name} = 0; {idx_name} < ({list_code}).len; ) {{"
        ));
        self.indent += 1;
        if *mutable {
            let alias = format!("({list_code}).items[{idx_name}]");
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert(
                    name.clone(),
                    Local {
                        c_name: alias,
                        ty: item_ty,
                    },
                );
            }
            self.line(&format!("bool {removed_name} = false;"));
            self.for_mut_lists.push(ForMutContext {
                list_code: list_code.clone(),
                removed_flag: removed_name.clone(),
            });
            self.continue_steps
                .push(Some(format!("if (!{removed_name}) {{ {idx_name}++; }}")));
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            self.for_mut_lists.pop();
            result?;
            self.line(&format!("if (!{removed_name}) {{ {idx_name}++; }}"));
            self.indent -= 1;
            self.line("}");
        } else {
            let item_c = self.bind(name, item_ty);
            self.line(&format!(
                "{} {} = ({list_code}).items[{idx_name}];",
                self.c_type_name(item_ty),
                item_c
            ));
            self.continue_steps.push(Some(format!("{idx_name}++;")));
            let result = self.emit_scoped_block(body, CType::Unit);
            self.continue_steps.pop();
            result?;
            self.line(&format!("{idx_name}++;"));
            self.indent -= 1;
            self.line("}");
        }
        self.scopes.pop();
        Ok(())
    }

    fn emit_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        ret: CType,
        span: Span,
    ) -> Cg<()> {
        self.emit_match_inner(scrutinee, arms, ret, span, None)
    }

    fn emit_value_block_into(&mut self, block: &Block, ty: CType, dest: &str) -> Cg<()> {
        let function_ret = self.return_types.last().copied().unwrap_or(CType::Unit);
        for statement in &block.statements {
            self.statement(statement, function_ret)?;
        }
        if let Some(tail) = &block.tail {
            match &tail.kind {
                ExprKind::Return(_)
                | ExprKind::Break { .. }
                | ExprKind::Continue { .. }
                | ExprKind::Throw(_) => {
                    self.expr_statement(tail, function_ret)?;
                }
                ExprKind::While { .. } | ExprKind::For { .. } | ExprKind::Loop { .. } => {
                    self.expr_statement(tail, function_ret)?;
                }
                _ => {
                    if ty == CType::Unit {
                        self.expr_statement(tail, ty)?;
                    } else {
                        let value = self.coerce_expr(tail, ty)?;
                        self.line(&format!("{dest} = {value};"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Emit the condition and binding aliases for a pattern against `access`.
    fn pattern_condition(
        &mut self,
        pattern: &Pattern,
        access: &str,
        ty: CType,
        bindings: &mut Vec<(String, Local)>,
        conds: &mut Vec<String>,
    ) -> Cg<()> {
        match &pattern.kind {
            PatternKind::Wildcard => Ok(()),
            PatternKind::Binding { name, sub } => {
                if name != "_" {
                    bindings.push((
                        name.clone(),
                        Local {
                            c_name: format!("({access})"),
                            ty,
                        },
                    ));
                }
                if let Some(sub) = sub {
                    self.pattern_condition(sub, access, ty, bindings, conds)?;
                }
                Ok(())
            }
            PatternKind::Literal(literal) => {
                let condition = match literal {
                    PatternLiteral::Int(value) => {
                        format!("(({access}) == INT64_C({value}))")
                    }
                    PatternLiteral::Bool(value) => {
                        format!("(({access}) == {})", if *value { "true" } else { "false" })
                    }
                    PatternLiteral::Float(value) => {
                        format!("(({access}) == ({value:?}))")
                    }
                    PatternLiteral::Text(value) => {
                        format!("m_text_eq(({access}), m_text({}))", c_string(value))
                    }
                    PatternLiteral::Char(value) => {
                        format!("(({access}) == {})", *value as i64)
                    }
                };
                conds.push(condition);
                Ok(())
            }
            PatternKind::Range {
                start,
                end,
                inclusive,
            } => {
                let (PatternLiteral::Int(lo), PatternLiteral::Int(hi)) = (start, end) else {
                    return Err(self.unsupported("this range pattern", pattern.span));
                };
                let op = if *inclusive { "<=" } else { "<" };
                conds.push(format!(
                    "(({access}) >= INT64_C({lo}) && ({access}) {op} INT64_C({hi}))"
                ));
                Ok(())
            }
            PatternKind::Tuple(patterns) => {
                let CType::Struct(index) = ty else {
                    return Err(self.unsupported("this tuple pattern", pattern.span));
                };
                let fields = self.structs[index].fields.clone();
                for (position, sub) in patterns.iter().enumerate() {
                    let Some((field, field_ty)) = fields.get(position).cloned() else {
                        return Err(self.unsupported("this tuple pattern", sub.span));
                    };
                    let child = format!("({access}).{field}");
                    self.pattern_condition(sub, &child, field_ty, bindings, conds)?;
                }
                Ok(())
            }
            PatternKind::Struct { fields, path, .. } => {
                if let Some(index) = self.resolve_struct_in(self.current_module, path) {
                    let struct_fields = self.structs[index].fields.clone();
                    for (name, sub) in fields {
                        let Some((_, field_ty)) = struct_fields
                            .iter()
                            .find(|(field, _)| field == name)
                            .cloned()
                        else {
                            return Err(self.unsupported(
                                &format!("the field `{name}` in this pattern"),
                                sub.span,
                            ));
                        };
                        let child = format!("({access}).{}", c_field_name(name));
                        self.pattern_condition(sub, &child, field_ty, bindings, conds)?;
                    }
                    return Ok(());
                }
                let CType::Struct(index) = ty else {
                    return Err(self.unsupported("this struct pattern", pattern.span));
                };
                let struct_fields = self.structs[index].fields.clone();
                for (name, sub) in fields {
                    let Some((_, field_ty)) = struct_fields
                        .iter()
                        .find(|(field, _)| field == name)
                        .cloned()
                    else {
                        return Err(self.unsupported(
                            &format!("the field `{name}` in this pattern"),
                            sub.span,
                        ));
                    };
                    let child = format!("({access}).{}", c_field_name(name));
                    self.pattern_condition(sub, &child, field_ty, bindings, conds)?;
                }
                Ok(())
            }
            PatternKind::Enum {
                variant,
                path,
                fields,
                named,
                ..
            } => {
                let mut variant_owned = variant.clone();
                if variant_owned.is_empty() {
                    if let Some(last) = path.as_ref().and_then(|p| p.last()) {
                        variant_owned = last.clone();
                    }
                }
                let variant = &variant_owned;
                match ty {
                    CType::Option(id) => {
                        let inner = self.option_types.borrow()[id];
                        match variant.as_str() {
                            "Some" => {
                                conds.push(format!("(({access}).present)"));
                                if let Some(sub) = fields.first() {
                                    let child = format!("(*({access}).value)");
                                    self.pattern_condition(sub, &child, inner, bindings, conds)?;
                                }
                            }
                            "None" => conds.push(format!("(!({access}).present)")),
                            _ => {
                                return Err(self.unsupported(
                                    &format!("the option variant `.{variant}`"),
                                    pattern.span,
                                ))
                            }
                        }
                        Ok(())
                    }
                    CType::Result(id) => {
                        let (ok_ty, err_ty) = self.result_types.borrow()[id];
                        match variant.as_str() {
                            "Ok" => {
                                conds.push(format!("(({access}).ok)"));
                                if let Some(sub) = fields.first() {
                                    let child = format!("(({access}).ok_value)");
                                    self.pattern_condition(sub, &child, ok_ty, bindings, conds)?;
                                }
                            }
                            "Err" => {
                                conds.push(format!("(!({access}).ok)"));
                                if let Some(sub) = fields.first() {
                                    let child = format!("(({access}).err_value)");
                                    self.pattern_condition(sub, &child, err_ty, bindings, conds)?;
                                }
                            }
                            _ => {
                                return Err(self.unsupported(
                                    &format!("the result variant `.{variant}`"),
                                    pattern.span,
                                ))
                            }
                        }
                        Ok(())
                    }
                    CType::PayloadEnum(index) => {
                        let Some(tag) = self.enum_tag_name(index, variant) else {
                            return Err(self.unsupported(
                                &format!("unknown enum variant `{variant}`"),
                                pattern.span,
                            ));
                        };
                        conds.push(format!("(({access}).tag == {tag})"));
                        let variant_fields = self.enums[index]
                            .variant_fields
                            .get(variant)
                            .cloned()
                            .unwrap_or_default();
                        for (position, sub) in fields.iter().enumerate() {
                            let Some((name, field_ty)) = variant_fields.get(position).cloned()
                            else {
                                return Err(
                                    self.unsupported("this payload pattern arity", sub.span)
                                );
                            };
                            let child = if Self::enum_field_is_boxed(index, field_ty) {
                                format!(
                                    "(*(({access}).u.v_{}.f_{}))",
                                    sanitize(variant),
                                    sanitize(&name)
                                )
                            } else {
                                format!(
                                    "({access}).u.v_{}.f_{}",
                                    sanitize(variant),
                                    sanitize(&name)
                                )
                            };
                            self.pattern_condition(sub, &child, field_ty, bindings, conds)?;
                        }
                        for (name, sub) in named {
                            let Some((field_name, field_ty)) = variant_fields
                                .iter()
                                .find(|(candidate, _)| candidate == name)
                                .cloned()
                            else {
                                return Err(self.unsupported(
                                    &format!("the field `{name}` in this pattern"),
                                    sub.span,
                                ));
                            };
                            let child = if Self::enum_field_is_boxed(index, field_ty) {
                                format!(
                                    "(*(({access}).u.v_{}.f_{}))",
                                    sanitize(variant),
                                    sanitize(&field_name)
                                )
                            } else {
                                format!(
                                    "({access}).u.v_{}.f_{}",
                                    sanitize(variant),
                                    sanitize(&field_name)
                                )
                            };
                            self.pattern_condition(sub, &child, field_ty, bindings, conds)?;
                        }
                        Ok(())
                    }
                    CType::Enum(index) => {
                        let Some(constant) = self.enum_constant(index, variant) else {
                            return Err(self.unsupported(
                                &format!("unknown enum variant `{variant}`"),
                                pattern.span,
                            ));
                        };
                        conds.push(format!("(({access}) == {constant})"));
                        Ok(())
                    }
                    _ => Err(self
                        .unsupported("this `match` pattern in the native backend", pattern.span)),
                }
            }
        }
    }

    fn emit_match_inner(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        ret: CType,
        span: Span,
        dest: Option<String>,
    ) -> Cg<()> {
        let ty = self.ty(scrutinee)?;
        let code = self.expr(scrutinee)?;
        let temp = self.bind("match_value", ty);
        self.line(&format!("{} {temp} = {code};", self.c_type_name(ty)));
        let mut first = true;
        for arm in arms {
            let mut bindings: Vec<(String, Local)> = Vec::new();
            let mut conds: Vec<String> = Vec::new();
            self.pattern_condition(&arm.pattern, &temp, ty, &mut bindings, &mut conds)?;
            self.scopes.push(HashMap::new());
            if let Some(scope) = self.scopes.last_mut() {
                for (name, local) in bindings {
                    scope.insert(name, local);
                }
            }
            if let Some(guard) = &arm.guard {
                let guard_code = self.expr(guard)?;
                conds.push(format!("({guard_code})"));
            }
            let condition = if conds.is_empty() {
                "true".to_string()
            } else {
                conds.join(" && ")
            };
            if first {
                self.line(&format!("if ({condition}) {{"));
                first = false;
            } else {
                self.line(&format!("}} else if ({condition}) {{"));
            }
            self.indent += 1;
            self.defers.push(Vec::new());
            let body = &arm.body;
            let is_control = matches!(
                body.kind,
                ExprKind::If { .. }
                    | ExprKind::While { .. }
                    | ExprKind::For { .. }
                    | ExprKind::Loop { .. }
                    | ExprKind::Match { .. }
                    | ExprKind::Return(_)
                    | ExprKind::Throw(_)
                    | ExprKind::Break { .. }
                    | ExprKind::Continue { .. }
            );
            if let Some(dest) = &dest {
                match &body.kind {
                    ExprKind::Block(block) => {
                        let dest = dest.clone();
                        self.emit_value_block_into(block, ret, &dest)?;
                    }
                    _ if is_control => {
                        let function_ret = self.return_types.last().copied().unwrap_or(CType::Unit);
                        self.expr_statement(body, function_ret)?;
                    }
                    _ => {
                        if ret == CType::Unit {
                            self.expr_statement(body, ret)?;
                        } else {
                            let value = self.coerce_expr(body, ret)?;
                            self.line(&format!("{dest} = {value};"));
                        }
                    }
                }
            } else {
                match &body.kind {
                    ExprKind::Block(block) => self.emit_block_contents(block, ret)?,
                    _ if is_control => self.expr_statement(body, ret)?,
                    _ => {
                        if ret == CType::Unit {
                            self.expr_statement(body, ret)?;
                        } else {
                            let value = self.coerce_expr(body, ret)?;
                            self.line(&format!("return {value};"));
                        }
                    }
                }
            }
            let deferred = self.emit_current_defers();
            self.defers.pop();
            self.scopes.pop();
            self.indent -= 1;
            deferred?;
        }
        if !first {
            self.line("}");
        }
        Ok(())
    }

    fn emit_catch_body(
        &mut self,
        block: &Block,
        ty: CType,
        dest: Option<String>,
        binding: Option<(&str, CType, String)>,
    ) -> Cg<()> {
        self.scopes.push(HashMap::new());
        self.defers.push(Vec::new());
        if let Some((name, error_ty, code)) = binding {
            let c_name = self.bind(name, error_ty);
            self.line(&format!(
                "{} {} = {};",
                self.c_type_name(error_ty),
                c_name,
                code
            ));
        }
        let result = if ty == CType::Unit {
            self.emit_block_contents(block, ty)
        } else {
            let dest = dest.unwrap_or_default();
            self.emit_value_block_into(block, ty, &dest)
        };
        if result.is_ok() {
            self.emit_current_defers()?;
        }
        self.defers.pop();
        self.scopes.pop();
        result
    }

    fn emit_catch(&mut self, inner: &Expr, binding: &str, block: &Block, span: Span) -> Cg<String> {
        let inner_ty = self.ty(inner)?;
        let (result_ty, err_ty, inner_result) = match inner_ty {
            CType::Result(id) => {
                let (ok, err) = self.result_types.borrow()[id];
                (ok, Some(err), Some(id))
            }
            other => (other, self.infer_throw_type(inner), None),
        };
        self.counter += 1;
        let id = self.counter;
        let frame = format!("mframe_{id}");
        let temp = format!("mv_catch_{id}");
        let has_binding = !binding.is_empty() && binding != "_";
        if result_ty != CType::Unit {
            let initial = self.default_code(result_ty)?;
            self.line(&format!(
                "{} {temp} = {initial};",
                self.c_type_name(result_ty)
            ));
        }
        self.line("{");
        self.indent += 1;
        self.line(&format!("MRtTryFrame {frame};"));
        self.line(&format!("{frame}.prev = m_rt_try_top;"));
        self.line(&format!("m_rt_try_top = &{frame};"));
        self.line(&format!("if (setjmp({frame}.env) == 0) {{"));
        self.indent += 1;
        if let Some(result_id) = inner_result {
            let (ok_ty, err_value_ty) = self.result_types.borrow()[result_id];
            let code = self.expr(inner)?;
            let value = format!("mval_{id}");
            self.line(&format!("mres_{result_id} {value} = {code};"));
            self.line(&format!("if ({value}.ok) {{"));
            self.indent += 1;
            self.line(&format!("m_rt_try_top = {frame}.prev;"));
            if result_ty != CType::Unit {
                let ok_code = self.convert_code(&format!("{value}.ok_value"), ok_ty, result_ty)?;
                self.line(&format!("{temp} = {ok_code};"));
            }
            self.indent -= 1;
            self.line("} else {");
            self.indent += 1;
            self.line(&format!("m_rt_try_top = {frame}.prev;"));
            let bind = has_binding.then(|| (binding, err_value_ty, format!("{value}.err_value")));
            self.emit_catch_body(
                block,
                result_ty,
                (result_ty != CType::Unit).then(|| temp.clone()),
                bind,
            )?;
            self.indent -= 1;
            self.line("}");
        } else {
            let code = self.expr(inner)?;
            let inner_temp = format!("minner_{id}");
            if inner_ty == CType::Unit {
                self.line(&format!("(void)({code});"));
                self.line(&format!("m_rt_try_top = {frame}.prev;"));
            } else {
                self.line(&format!(
                    "{} {inner_temp} = {code};",
                    self.c_type_name(inner_ty)
                ));
                self.line(&format!("m_rt_try_top = {frame}.prev;"));
                let converted = self.convert_code(&inner_temp, inner_ty, result_ty)?;
                if result_ty != CType::Unit {
                    self.line(&format!("{temp} = {converted};"));
                } else {
                    self.line(&format!("(void)({converted});"));
                }
            }
        }
        self.indent -= 1;
        self.line("} else {");
        self.indent += 1;
        let bind = if has_binding {
            let error_ty = err_ty.ok_or_else(|| {
                self.unsupported("this `catch` binding type in the native backend", span)
            })?;
            let unpacked = self.unpack_error_expr(error_ty, "m_rt_cur_error");
            Some((binding, error_ty, unpacked))
        } else {
            None
        };
        self.emit_catch_body(
            block,
            result_ty,
            (result_ty != CType::Unit).then(|| temp.clone()),
            bind,
        )?;
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
        if result_ty == CType::Unit {
            Ok("0".to_string())
        } else {
            Ok(temp)
        }
    }

    fn expr(&mut self, expr: &Expr) -> Cg<String> {
        match &expr.kind {
            ExprKind::Int(value) => Ok(format!("INT64_C({value})")),
            ExprKind::Float(value) => {
                if value.is_finite() {
                    let text = format!("{value:?}");
                    Ok(format!("({text})"))
                } else if value.is_nan() {
                    Ok("NAN".into())
                } else if *value > 0.0 {
                    Ok("INFINITY".into())
                } else {
                    Ok("(-INFINITY)".into())
                }
            }
            ExprKind::Bool(value) => Ok(if *value { "true" } else { "false" }.into()),
            ExprKind::Text(parts) => self.emit_text(parts),
            ExprKind::Char(value) => Ok(format!("INT64_C({})", *value as u32)),
            ExprKind::Bytes(bytes) => {
                if bytes.is_empty() {
                    Ok("m_int_list(0, NULL)".into())
                } else {
                    let items = bytes
                        .iter()
                        .map(|b| b.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Ok(format!(
                        "m_int_list({}, (int64_t[]){{{}}})",
                        bytes.len(),
                        items
                    ))
                }
            }
            ExprKind::Array(items) => self.emit_array(items, None, expr.span),
            ExprKind::Tuple(items) => {
                let ty = self.ty(expr)?;
                let CType::Struct(index) = ty else {
                    return Err(self.unsupported("this tuple in the native backend", expr.span));
                };
                let fields = self.structs[index].fields.clone();
                let mut parts = Vec::new();
                for (position, (_, field_ty)) in fields.iter().enumerate() {
                    let Some(item) = items.get(position) else {
                        return Err(
                            self.unsupported("this tuple arity in the native backend", expr.span)
                        );
                    };
                    let value = self.coerce_expr(item, *field_ty)?;
                    parts.push(format!(".f{position} = {value}"));
                }
                Ok(format!(
                    "({}){{ {} }}",
                    self.structs[index].c_name,
                    parts.join(", ")
                ))
            }
            ExprKind::MapLit(entries) => {
                let ty = self.ty(expr)?;
                let CType::Map(id) = ty else {
                    return Err(self.unsupported("this map literal", expr.span));
                };
                let (key_ty, value_ty) = self.map_types.borrow()[id];
                let ctor = self.map_ctor_helper(id)?;
                let setter = self.map_set_helper(id)?;
                let temp = self.bind("map_lit", ty);
                let c_name = self.c_type_name(ty);
                self.line(&format!("{c_name} {temp} = {ctor}();"));
                for (key, value) in entries {
                    let key_code = self.coerce_expr(key, key_ty)?;
                    let value_code = self.coerce_expr(value, value_ty)?;
                    self.line(&format!("{setter}({temp}, {key_code}, {value_code});"));
                }
                Ok(temp)
            }
            ExprKind::Object(fields) => self.struct_literal(fields, None, expr.span),
            ExprKind::Path(path) => self.path_expr(path, expr.span),
            ExprKind::Variant { name, args } => {
                if let Ok(CType::Result(id)) = self.ty(expr) {
                    let (ok_ty, err_ty) = self.result_types.borrow()[id];
                    if name == "Ok" && args.len() == 1 {
                        let value = self.coerce_expr(&args[0], ok_ty)?;
                        return Ok(format!("m_res_{id}_ok({value})"));
                    }
                    if name == "Err" && args.len() == 1 {
                        let value = self.coerce_expr(&args[0], err_ty)?;
                        return Ok(format!("m_res_{id}_err({value})"));
                    }
                    return Err(self.unsupported("this Result variant", expr.span));
                }
                if let Ok(CType::Option(id)) = self.ty(expr) {
                    if name == "None" && args.is_empty() {
                        return Ok(format!("m_opt_{id}_none()"));
                    }
                    if name == "Some" && args.len() == 1 {
                        let inner = self.option_types.borrow()[id];
                        let value = self.coerce_expr(&args[0], inner)?;
                        return Ok(format!("m_opt_{id}_some({value})"));
                    }
                }
                let ty = self.ty(expr)?;
                match ty {
                    CType::Enum(enum_index) | CType::PayloadEnum(enum_index) => {
                        if !self.enums[enum_index].variants.contains_key(name) {
                            return Err(
                                self.unsupported(&format!("the enum variant `.{name}`"), expr.span)
                            );
                        }
                        let variant_fields = self.enums[enum_index]
                            .variant_fields
                            .get(name)
                            .cloned()
                            .unwrap_or_default();
                        let mut fields = Vec::new();
                        for (position, arg) in args.iter().enumerate() {
                            let key = variant_fields
                                .get(position)
                                .map(|(field, _)| field.clone())
                                .unwrap_or_else(|| format!("f{position}"));
                            fields.push((key, arg.clone()));
                        }
                        if !variant_fields.is_empty() {
                            return self.payload_enum_value(enum_index, name, &fields, expr.span);
                        }
                        if args.is_empty() {
                            return self
                                .enum_unit_value(enum_index, name)
                                .ok_or_else(|| self.unsupported("this enum variant", expr.span));
                        }
                        Err(self.unsupported("payload enum variants with arguments", expr.span))
                    }
                    _ => {
                        if args.is_empty() {
                            if let Some(constant) = self.enum_constant_direct(expr) {
                                return Ok(constant);
                            }
                        }
                        Err(self.unsupported("this enum variant", expr.span))
                    }
                }
            }
            ExprKind::StructLit { path, fields } => {
                if path.len() == 2 {
                    if let Some(enum_index) = self.resolve_enum_in(self.current_module, &path[..1])
                    {
                        let variant = &path[1];
                        if self.enums[enum_index].variants.contains_key(variant) {
                            return self.payload_enum_value(enum_index, variant, fields, expr.span);
                        }
                    }
                }
                self.struct_literal(fields, None, expr.span)
            }
            ExprKind::Index { base, index } => {
                let base_ty = self.ty(base)?;
                if let CType::Map(id) = base_ty {
                    let (key_ty, _) = self.map_types.borrow()[id];
                    let key = self.coerce_expr(index, key_ty)?;
                    let base_code = self.expr(base)?;
                    let lookup = self.map_lookup_helper(id)?;
                    return Ok(format!("{lookup}({base_code}, {key})"));
                }
                if base_ty == CType::Json {
                    let key = self.coerce_expr(index, CType::Text)?;
                    let base_code = self.expr(base)?;
                    let opt = self.option_type(CType::Json);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json, MStr *key) {{\n    MJson *found = m_rt_json_get_key(json, key);\n    if (!found) return m_opt_{opt}_none();\n    return m_opt_{opt}_some(found);\n}}\n"));
                    return Ok(format!("{helper}({base_code}, {key})"));
                }
                if let CType::Struct(struct_index) = base_ty {
                    if let ExprKind::Text(parts) = &index.kind {
                        if parts.len() == 1 {
                            if let TextPart::Literal(field) = &parts[0] {
                                if let Some((_, field_ty)) = self.structs[struct_index]
                                    .fields
                                    .iter()
                                    .find(|(candidate, _)| candidate == field)
                                    .cloned()
                                {
                                    let base_code = self.expr(base)?;
                                    let code = format!("({base_code}).{}", c_field_name(field));
                                    if self.ty(expr).ok() == Some(field_ty) {
                                        return Ok(code);
                                    }
                                    return Ok(self.convert_code(
                                        &code,
                                        field_ty,
                                        self.ty(expr)?,
                                    )?);
                                }
                            }
                        }
                    }
                }
                let index_code = self.coerce_expr(index, CType::Int)?;
                let Some((_, prefix, _, _)) = self.list_info(base_ty) else {
                    return Err(self.unsupported("index access in the native backend", expr.span));
                };
                let base_code = self.expr(base)?;
                Ok(format!("{prefix}_get({base_code}, {index_code})"))
            }
            ExprKind::Field { base, name } => {
                if let ExprKind::Path(path) = &base.kind {
                    if let Some(enum_index) = self.resolve_enum_in(self.current_module, path) {
                        if let Some(constant) = self.enum_unit_value(enum_index, name) {
                            return Ok(constant);
                        }
                    }
                    if path.len() == 1 {
                        let mut full = path.clone();
                        full.push(name.clone());
                        if let Some(constant) = self.resolve_constant(&full) {
                            return self.literal_typed(&constant.value, Some(constant.ty));
                        }
                    }
                }
                let base_code = self.expr(base)?;
                match self.ty(base)? {
                    CType::Struct(index) => {
                        if self.structs[index]
                            .fields
                            .iter()
                            .any(|(field, _)| field == name)
                        {
                            Ok(format!("({base_code}).{}", c_field_name(name)))
                        } else {
                            Err(self.unsupported(
                                &format!("the field `{name}` in the native backend"),
                                expr.span,
                            ))
                        }
                    }
                    CType::PayloadEnum(index) => {
                        let def = self.enums[index].clone();
                        let mut arms = Vec::new();
                        let mut field_ty = None;
                        for (variant, fields) in &def.variant_fields {
                            if let Some((_, ty)) = fields.iter().find(|(field, _)| field == name) {
                                field_ty = Some(*ty);
                                let Some(tag) = self.enum_tag_name(index, variant) else {
                                    continue;
                                };
                                let access = if Self::enum_field_is_boxed(index, *ty) {
                                    format!(
                                        "(*value.u.v_{}.f_{})",
                                        sanitize(variant),
                                        sanitize(name)
                                    )
                                } else {
                                    format!("value.u.v_{}.f_{}", sanitize(variant), sanitize(name))
                                };
                                arms.push(format!("        case {tag}: return {access};\n"));
                            }
                        }
                        let Some(ty) = field_ty else {
                            return Err(self.unsupported(
                                &format!("the field `{name}` in the native backend"),
                                expr.span,
                            ));
                        };
                        let ret_c = self.c_type_name(ty);
                        let source = format!(
                            "static {ret_c} @H@({} value) {{\n    switch (value.tag) {{\n{}        default: m_panic(m_text(\"field access on wrong enum variant\"));\n    }}\n    return ({ret_c}){{0}};\n}}\n",
                            def.c_name,
                            arms.join("")
                        );
                        let helper = self.add_helper(source);
                        Ok(format!("{helper}({base_code})"))
                    }
                    CType::Option(id) => {
                        let inner = self.option_types.borrow()[id];
                        if let CType::Struct(index) = inner {
                            if self.structs[index]
                                .fields
                                .iter()
                                .any(|(field, _)| field == name)
                            {
                                return Ok(format!(
                                    "(m_opt_{id}_unwrap({base_code})).{}",
                                    c_field_name(name)
                                ));
                            }
                        }
                        Err(self.unsupported(
                            "field access on this optional value in the native backend",
                            expr.span,
                        ))
                    }
                    _ => Err(self.unsupported(
                        "field access on this value in the native backend",
                        expr.span,
                    )),
                }
            }
            ExprKind::OptionalField { base, name } => {
                let base_code = self.expr(base)?;
                match self.ty(base)? {
                    CType::Option(id) => {
                        let inner = self.option_types.borrow()[id];
                        if let CType::Struct(index) = inner {
                            if self.structs[index]
                                .fields
                                .iter()
                                .any(|(field, _)| field == name)
                            {
                                return Ok(format!(
                                    "(m_opt_{id}_unwrap({base_code})).{}",
                                    c_field_name(name)
                                ));
                            }
                        }
                        Err(self.unsupported(
                            "optional field access on this value in the native backend",
                            expr.span,
                        ))
                    }
                    _ => Err(self.unsupported(
                        "optional field access on this value in the native backend",
                        expr.span,
                    )),
                }
            }
            ExprKind::Call { callee, args } => self.call(callee, args, expr),
            ExprKind::GenericCall {
                path,
                type_args,
                args,
            } => self.generic_call(path, type_args, args, expr),
            ExprKind::MethodCall {
                receiver,
                name,
                type_args,
                args,
            } => self.method_call(receiver, name, type_args, args, expr.span),
            ExprKind::Unary { op, expr: inner } => {
                let code = self.expr(inner)?;
                let ty = self.ty(inner)?;
                Ok(match (op, ty) {
                    (UnOp::Neg, CType::Int) => format!("m_neg_int({code})"),
                    (UnOp::Neg, CType::Float) => format!("(-({code}))"),
                    (UnOp::Neg, CType::Number) => format!("m_num_neg({code})"),
                    (UnOp::Not, CType::Bool) => format!("(!({code}))"),
                    (UnOp::BitNot, CType::Int) => format!("(~({code}))"),
                    _ => return Err(self.unsupported("this unary operator", expr.span)),
                })
            }
            ExprKind::Binary { op, left, right } => self.binary(*op, left, right, expr.span),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let start_code = self.coerce_expr(start, CType::Int)?;
                let end_code = self.coerce_expr(end, CType::Int)?;
                Ok(format!(
                    "((MRange){{{start_code}, {end_code}, {}}} )",
                    if *inclusive { "true" } else { "false" }
                ))
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let ty = self.ty(expr)?;
                if ty == CType::Unit {
                    return Err(
                        self.unsupported("`if` used as a value in the native backend", expr.span)
                    );
                }
                let condition = self.expr(cond)?;
                let then_code = self.block_value_expr(then_block, ty)?;
                let else_code = match else_branch.as_deref() {
                    Some(Expr {
                        kind: ExprKind::If { .. },
                        ..
                    }) => self.expr(else_branch.as_deref().unwrap())?,
                    Some(Expr {
                        kind: ExprKind::Block(block),
                        ..
                    }) => self.block_value_expr(block, ty)?,
                    Some(other) => self.coerce_expr(other, ty)?,
                    None => self.default_code(ty)?,
                };
                Ok(format!("(({condition}) ? ({then_code}) : ({else_code}))"))
            }
            ExprKind::IfLet { .. } => {
                Err(self.unsupported("`if let` in the native backend", expr.span))
            }
            ExprKind::Match { scrutinee, arms } => {
                let ty = self.ty(expr)?;
                if ty == CType::Unit {
                    self.emit_match_inner(scrutinee, arms, ty, expr.span, None)?;
                    return Ok("((void)0)".into());
                }
                let dest = self.bind("match_result", ty);
                let init = self.default_code(ty)?;
                self.line(&format!("{} {dest} = {init};", self.c_type_name(ty)));
                self.emit_match_inner(scrutinee, arms, ty, expr.span, Some(dest.clone()))?;
                Ok(dest)
            }
            ExprKind::Loop { .. } | ExprKind::While { .. } | ExprKind::For { .. } => {
                Err(self.unsupported("a loop used as a value in the native backend", expr.span))
            }
            ExprKind::Block(block) => {
                let ty = self.ty(expr)?;
                if ty == CType::Unit {
                    self.emit_scoped_block(
                        block,
                        self.return_types.last().copied().unwrap_or(CType::Unit),
                    )?;
                    return Ok("((void)0)".into());
                }
                let dest = self.bind("block_value", ty);
                let init = self.default_code(ty)?;
                self.line(&format!("{} {dest} = {init};", self.c_type_name(ty)));
                self.line("{");
                self.indent += 1;
                let result = self.emit_value_block_into(block, ty, &dest);
                self.indent -= 1;
                self.line("}");
                result?;
                Ok(dest)
            }
            ExprKind::Closure { params, body, .. } => {
                let CType::Function(id) = self.ty(expr)? else {
                    return Err(self.unsupported("this closure", expr.span));
                };
                let (name, env) = self.register_closure(id, params, body)?;
                Ok(format!(
                    "(MClosure){{ .invoke = (void (*)(void)){name}, .env = {env} }}"
                ))
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.ty(inner)?;
                if let CType::Result(id) = inner_ty {
                    let (ok_ty, err_ty) = self.result_types.borrow()[id];
                    let code = self.expr(inner)?;
                    self.counter += 1;
                    let temp = format!("mv_try_{}", self.counter);
                    self.line(&format!("mres_{id} {temp} = {code};"));
                    self.line(&format!(
                        "if (!{temp}.ok) {{ {} }}",
                        self.raise_statement(err_ty, &format!("{temp}.err_value"))
                    ));
                    if ok_ty == CType::Unit {
                        Ok("0".to_string())
                    } else {
                        Ok(format!("({temp}.ok_value)"))
                    }
                } else {
                    self.expr(inner)
                }
            }
            ExprKind::Catch {
                expr: inner,
                binding,
                block,
            } => self.emit_catch(inner, binding, block, expr.span),
            ExprKind::Return(_) => Err(self.unsupported("`return` here", expr.span)),
            ExprKind::Throw(_) => Err(self.unsupported("`throw` in the native backend", expr.span)),
            ExprKind::Break { .. } | ExprKind::Continue { .. } => {
                Err(self.unsupported("`break` or `continue` as a value", expr.span))
            }
            ExprKind::Cast { expr: inner, ty } => {
                let code = self.expr(inner)?;
                let from = self.ty(inner)?;
                let to = self.resolve_type(ty)?;
                self.convert_code(&code, from, to)
                    .map_err(|_| self.unsupported("this cast in the native backend", expr.span))
            }
            ExprKind::Unsafe(_) => {
                Err(self.unsupported("`unsafe` in the native backend", expr.span))
            }
            ExprKind::Spread(_) => {
                Err(self.unsupported("spread arguments in the native backend", expr.span))
            }
        }
    }

    fn register_closure(
        &mut self,
        id: usize,
        params: &[Param],
        body: &Expr,
    ) -> Cg<(String, String)> {
        let signature = self.fn_type(id);
        if params.len() != signature.params.len() {
            return Err(Diagnostic::error(
                "N001",
                "closure parameter count does not match its type",
                body.span,
            ));
        }
        let number = self.closure_counter;
        self.closure_counter += 1;
        let name = format!("mclosure_{number}");
        let env_type = format!("mclosure_env_{number}");
        let mut visible: BTreeMap<String, Local> = BTreeMap::new();
        for scope in &self.scopes {
            for (key, local) in scope {
                visible.insert(key.clone(), local.clone());
            }
        }
        for param in params {
            visible.remove(&param.name);
        }
        let captures: Vec<(String, Local)> = visible
            .into_iter()
            .filter(|(_, local)| local.ty != CType::Unit)
            .collect();
        let mut env_def = String::new();
        if captures.is_empty() {
            env_def.push_str(&format!("typedef struct {{ int unused; }} {env_type};\n"));
        } else {
            env_def.push_str(&format!("typedef struct {{\n"));
            for (index, (_, local)) in captures.iter().enumerate() {
                env_def.push_str(&format!("    {} f{index};\n", self.c_type_name(local.ty)));
            }
            env_def.push_str(&format!("}} {env_type};\n"));
        }
        let mut factory_params = Vec::new();
        let mut factory_args = Vec::new();
        let mut assignments = String::new();
        for (index, (_, local)) in captures.iter().enumerate() {
            factory_params.push(format!("{} p{index}", self.c_type_name(local.ty)));
            factory_args.push(format!("({})", local.c_name));
            assignments.push_str(&format!("    env->f{index} = p{index};\n"));
        }
        let factory = format!(
            "static void *{name}_env({params}) {{\n    {env_type} *env = ({env_type} *)malloc(sizeof({env_type}));\n    if (!env) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n{assignments}    return env;\n}}\n",
            params = if factory_params.is_empty() {
                "void".to_string()
            } else {
                factory_params.join(", ")
            }
        );
        let saved_out = std::mem::take(&mut self.out);
        let saved_indent = self.indent;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_counter = self.counter;
        self.indent = 0;
        self.counter = 0;
        self.scopes.push(HashMap::new());
        let mut c_params = vec!["void *env".to_string()];
        for (param, ty) in params.iter().zip(&signature.params) {
            let c_name = self.bind(&param.name, *ty);
            c_params.push(format!("{} {}", self.c_type_name(*ty), c_name));
        }
        let result = (|| -> Cg<()> {
            self.line(&format!(
                "static {} {}({}) {{",
                self.c_type_name(signature.ret),
                name,
                c_params.join(", ")
            ));
            self.indent += 1;
            self.line(&format!("{env_type} *m_env = ({env_type} *)env;"));
            self.line("(void)m_env;");
            if let Some(scope) = self.scopes.last_mut() {
                for (index, (morrow_name, local)) in captures.iter().enumerate() {
                    scope.insert(
                        morrow_name.clone(),
                        Local {
                            c_name: format!("(m_env->f{index})"),
                            ty: local.ty,
                        },
                    );
                }
            }
            self.defers.push(Vec::new());
            let body_result = match &body.kind {
                ExprKind::Block(block) => self.emit_block_contents(block, signature.ret),
                _ => {
                    let value = self.coerce_expr(body, signature.ret)?;
                    if signature.ret == CType::Unit {
                        self.line(&format!("(void)({value});"));
                    } else {
                        self.line(&format!("return {value};"));
                    }
                    Ok(())
                }
            };
            if body_result.is_ok() {
                self.emit_current_defers()?;
            }
            self.defers.pop();
            body_result?;
            self.indent -= 1;
            self.line("}");
            Ok(())
        })();
        let thunk_body = std::mem::replace(&mut self.out, saved_out);
        self.indent = saved_indent;
        self.scopes = saved_scopes;
        self.defers = saved_defers;
        self.counter = saved_counter;
        result?;
        self.closures.push(ClosureThunk {
            name: name.clone(),
            params: signature.params,
            ret: signature.ret,
            body: thunk_body,
            env_def,
            factory,
        });
        let env_expr = if factory_args.is_empty() {
            format!("{name}_env()")
        } else {
            format!("{name}_env({})", factory_args.join(", "))
        };
        Ok((name, env_expr))
    }

    fn block_value_expr(&mut self, block: &Block, ty: CType) -> Cg<String> {
        if !block.statements.is_empty() {
            return Err(self.unsupported(
                "an `if` block with statements used as a value in the native backend",
                block.span,
            ));
        }
        match &block.tail {
            Some(tail) => self.coerce_expr(tail, ty),
            None => self.default_code(ty),
        }
    }

    fn expr_expected(&mut self, expr: &Expr, expected: Option<CType>) -> Cg<String> {
        if let ExprKind::Array(items) = &expr.kind {
            return self.emit_array(items, expected, expr.span);
        }
        self.expr(expr)
    }

    fn emit_array(&mut self, items: &[Expr], expected: Option<CType>, span: Span) -> Cg<String> {
        let ty = match expected.filter(|ty| self.list_info(*ty).is_some()) {
            Some(ty) => ty,
            None => {
                if items.is_empty() {
                    if let Some(Ty::List(inner)) | Some(Ty::Array(inner, _)) =
                        self.types.get(&span.start)
                    {
                        let element = self.c_type_from_ty(inner, span)?;
                        self.intern_list(element)
                    } else {
                        return Err(self.unsupported(
                            "an empty collection without a type annotation in the native backend",
                            span,
                        ));
                    }
                } else {
                    let item_types: Vec<CType> = items
                        .iter()
                        .map(|item| self.ty(item))
                        .collect::<Cg<Vec<_>>>()?;
                    if !item_types.is_empty()
                        && item_types
                            .iter()
                            .all(|ty| matches!(ty, CType::Int | CType::Float | CType::Number))
                    {
                        let promoted = if item_types
                            .iter()
                            .any(|ty| matches!(ty, CType::Float | CType::Number))
                        {
                            CType::Number
                        } else {
                            CType::Int
                        };
                        self.intern_list(promoted)
                    } else {
                        let first = self.ty(&items[0])?;
                        self.intern_list(first)
                    }
                }
            }
        };
        let Some((element, prefix, _, _)) = self.list_info(ty) else {
            return Err(self.unsupported("this collection type in the native backend", span));
        };
        let mut codes = Vec::new();
        for item in items {
            codes.push(self.coerce_expr(item, element)?);
        }
        if codes.is_empty() {
            Ok(format!("{prefix}_empty()"))
        } else {
            Ok(format!(
                "{prefix}_of({}, ({}[]){{{}}})",
                codes.len(),
                self.c_type_name(element),
                codes.join(", ")
            ))
        }
    }

    fn add_res_helper(&mut self, id: usize, params: &str, body: &str) -> String {
        self.add_helper(format!("static mres_{id} @H@({params}) {{\n{body}\n}}\n"))
    }

    fn io_error_ty(&self) -> Option<CType> {
        self.main_enums
            .get("IOError")
            .map(|index| self.enum_ctype(*index))
    }

    fn add_helper(&mut self, source: String) -> String {
        self.helper_counter += 1;
        let name = format!("m_ho_{}", self.helper_counter);
        self.helpers.push(source.replace("@H@", &name));
        name
    }

    fn order_gt(&self, ty: CType, left: &str, right: &str) -> String {
        match ty {
            CType::Int | CType::Enum(_) => format!("(({left}) > ({right}))"),
            CType::Float => format!(
                "(!isnan({left}) && !isnan({right}) && (({left}) > ({right})))"
            ),
            CType::Bool => format!("(({left}) && !({right}))"),
            CType::Text => format!("m_text_lt(({right}), ({left}))"),
            CType::Number => format!(
                "((({left}).is_float ? ({left}).f : (double)({left}).i) > (({right}).is_float ? ({right}).f : (double)({right}).i))"
            ),
            _ => "false".into(),
        }
    }

    fn closure_arg(&mut self, arg: &Arg, span: Span) -> Cg<String> {
        if arg.name.is_some() {
            return Err(self.unsupported("named arguments in the native backend", arg.value.span));
        }
        let _ = span;
        self.expr(&arg.value)
    }

    fn expr_type_robust(&self, expr: &Expr) -> Option<CType> {
        match &expr.kind {
            ExprKind::Int(_) | ExprKind::Char(_) => Some(CType::Int),
            ExprKind::Float(_) => Some(CType::Float),
            ExprKind::Bool(_) => Some(CType::Bool),
            ExprKind::Text(_) => Some(CType::Text),
            ExprKind::Call { callee, args } => {
                if let Some(path) = callee_path(callee) {
                    if path.len() == 2
                        && matches!(
                            path[0].as_str(),
                            "List" | "Set" | "Queue" | "Stack" | "Deque" | "Iterator" | "Map"
                        )
                        && (path[1] == "new" || path[1] == "of")
                    {
                        let elem = args
                            .first()
                            .and_then(|a| self.expr_type_robust(&a.value))
                            .unwrap_or(CType::Int);
                        return Some(match path[0].as_str() {
                            "List" => self.intern_list(elem),
                            "Map" => {
                                let value = args
                                    .get(1)
                                    .and_then(|a| self.expr_type_robust(&a.value))
                                    .unwrap_or(elem);
                                CType::Map(self.intern_map(elem, value))
                            }
                            "Set" => CType::Set(self.intern_elem(elem)),
                            "Queue" => CType::Queue(self.intern_elem(elem)),
                            "Stack" => CType::Stack(self.intern_elem(elem)),
                            "Deque" => CType::Deque(self.intern_elem(elem)),
                            _ => CType::Iterator(self.intern_elem(elem)),
                        });
                    }
                }
                if let Some(path) = callee_path(callee) {
                    if path.len() == 3 && path[0] == "std" {
                        if let Some(ty) = self.std_call_result_type(&path[1], &path[2], args) {
                            return Some(ty);
                        }
                    }
                    if path.len() == 2 {
                        if let Some(ty) = self.static_ext_result_type(&path, args) {
                            return Some(ty);
                        }
                    }
                    if let Some(sig) = self.resolve_function(&path) {
                        return Some(sig.ret);
                    }
                }
                self.ty(expr).ok()
            }
            ExprKind::MethodCall {
                receiver,
                name,
                args,
                ..
            } => {
                let rt = self
                    .expr_type_robust(receiver)
                    .or_else(|| self.ty(receiver).ok())?;
                self.method_result_type(rt, name, args)
                    .or_else(|| self.ty(expr).ok())
            }
            _ => self.ty(expr).ok(),
        }
    }

    fn method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        type_args: &[TypeExpr],
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let receiver_ty = self
            .expr_type_robust(receiver)
            .or_else(|| self.ty(receiver).ok())
            .ok_or_else(|| self.unsupported("the receiver type of this method call", span))?;
        if let CType::Struct(index) = receiver_ty {
            if !self.methods.contains_key(&(index, name.to_string())) {
                if let Some((decl, module)) = self
                    .generic_methods
                    .get(&(index, name.to_string()))
                    .cloned()
                {
                    return self.call_generic_method(
                        receiver,
                        receiver_ty,
                        &decl,
                        module,
                        type_args,
                        args,
                        span,
                    );
                }
            }
            if let Some(signature) = self.methods.get(&(index, name.to_string())).cloned() {
                let prepared = self.prepare_call_args(
                    name,
                    &signature.params[1..],
                    &signature.defaults[1..],
                    signature.variadic,
                    &signature.param_names[1..],
                    args,
                    span,
                )?;
                let mut values = Vec::new();
                if signature.mut_self {
                    let (place, _) = self.lvalue_code(receiver)?;
                    values.push(format!("&({place})"));
                } else {
                    values.push(self.expr(receiver)?);
                }
                values.extend(prepared);
                return Ok(format!("{}({})", signature.c_name, values.join(", ")));
            }
        }
        if let CType::Enum(index) | CType::PayloadEnum(index) = receiver_ty {
            if !self.enum_methods.contains_key(&(index, name.to_string())) {
                if let Some((decl, module)) = self
                    .generic_enum_methods
                    .get(&(index, name.to_string()))
                    .cloned()
                {
                    return self.call_generic_method(
                        receiver,
                        receiver_ty,
                        &decl,
                        module,
                        type_args,
                        args,
                        span,
                    );
                }
            }
            if let Some(signature) = self.enum_methods.get(&(index, name.to_string())).cloned() {
                let prepared = self.prepare_call_args(
                    name,
                    &signature.params[1..],
                    &signature.defaults[1..],
                    signature.variadic,
                    &signature.param_names[1..],
                    args,
                    span,
                )?;
                let mut values = Vec::new();
                if signature.mut_self {
                    let (place, _) = self.lvalue_code(receiver)?;
                    values.push(format!("&({place})"));
                } else {
                    values.push(self.expr(receiver)?);
                }
                values.extend(prepared);
                return Ok(format!("{}({})", signature.c_name, values.join(", ")));
            }
        }
        if let CType::Capability(kind) = receiver_ty {
            return self.capability_method_call(kind, name, args, span);
        }
        if receiver_ty == CType::File {
            return self.file_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::TextBuilder {
            return self.text_builder_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::Regex {
            return self.regex_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::Json {
            return self.json_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::Range {
            return self.range_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::Duration {
            return self.duration_method_call(receiver, name, args, span);
        }
        if receiver_ty == CType::DateTime {
            return self.datetime_method_call(receiver, name, args, span);
        }
        if matches!(receiver_ty, CType::Ext(_)) {
            return self.ext_pointer_method_call(receiver, receiver_ty, name, args, span);
        }
        if matches!(receiver_ty, CType::ArgParser | CType::ParsedArgs) {
            return self.cli_method_call(receiver, receiver_ty, name, args, span);
        }
        if let CType::Map(id) = receiver_ty {
            return self.map_method_call(receiver, id, name, args, span);
        }
        if matches!(
            receiver_ty,
            CType::Set(_)
                | CType::Queue(_)
                | CType::Stack(_)
                | CType::Deque(_)
                | CType::Iterator(_)
        ) {
            return self.collection_method_call(receiver, receiver_ty, name, args, span);
        }
        if let Some((element, prefix, c_name, _)) = self.list_info(receiver_ty) {
            return self.list_method_call(
                receiver,
                receiver_ty,
                element,
                &prefix,
                &c_name,
                name,
                args,
                span,
            );
        }
        match receiver_ty {
            CType::Text => match name {
                "toText" | "clone" => Ok(self.expr(receiver)?),
                "equals" if args.len() == 1 => {
                    let left = self.expr(receiver)?;
                    let right = self.expr(&args[0].value)?;
                    Ok(format!("m_text_eq({left}, {right})"))
                }
                "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual"
                    if args.len() == 1 =>
                {
                    let left = self.expr(receiver)?;
                    let right = self.expr(&args[0].value)?;
                    Ok(match name {
                        "compare" => format!(
                            "(m_text_lt({left}, {right}) ? -1 : (m_text_lt({right}, {left}) ? 1 : 0))"
                        ),
                        "lessThan" => format!("m_text_lt({left}, {right})"),
                        "lessThanOrEqual" => format!("!m_text_lt({right}, {left})"),
                        "greaterThan" => format!("m_text_lt({right}, {left})"),
                        _ => format!("!m_text_lt({left}, {right})"),
                    })
                }
                _ => self.text_method_call(receiver, name, args, span),
            },
            CType::Option(id) => self.option_method_call(receiver, id, name, args, span),
            CType::Result(id) => self.result_method_call(receiver, id, name, args, span),
            CType::Int => match name {
                "toText" => Ok(format!("m_text_of_int({})", self.expr(receiver)?)),
                "toUpper" => Ok(format!(
                    "m_text_upper(m_rt_char_to_text({}))",
                    self.expr(receiver)?
                )),
                "toLower" => Ok(format!(
                    "m_text_lower(m_rt_char_to_text({}))",
                    self.expr(receiver)?
                )),
                "clone" | "hash" => Ok(self.expr(receiver)?),
                "min" | "max" if args.len() == 1 => {
                    let left = self.expr(receiver)?;
                    let right = self.coerce_expr(&args[0].value, CType::Int)?;
                    let func = if name == "min" {
                        "m_math_min_i"
                    } else {
                        "m_math_max_i"
                    };
                    Ok(format!("{func}({left}, {right})"))
                }
                "clamp" if args.len() == 2 => {
                    let value = self.expr(receiver)?;
                    let min = self.coerce_expr(&args[0].value, CType::Int)?;
                    let max = self.coerce_expr(&args[1].value, CType::Int)?;
                    let helper = self.add_helper("static int64_t @H@(int64_t value, int64_t min, int64_t max) {\n    if (min > max) m_panic(m_text(\"Int.clamp needs min <= max\"));\n    return m_math_clamp_i(value, min, max);\n}\n".into());
                    Ok(format!("{helper}({value}, {min}, {max})"))
                }
                "equals" | "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual"
                    if args.len() == 1 =>
                {
                    let left = self.expr(receiver)?;
                    let right = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(match name {
                        "equals" => format!("({left} == {right})"),
                        "compare" => {
                            format!("(({left}) < ({right}) ? -1 : (({left}) > ({right}) ? 1 : 0))")
                        }
                        "lessThan" => format!("({left} < {right})"),
                        "lessThanOrEqual" => format!("({left} <= {right})"),
                        "greaterThan" => format!("({left} > {right})"),
                        _ => format!("({left} >= {right})"),
                    })
                }
                _ => Err(self.unsupported("this numeric method in the native backend", span)),
            },
            CType::Float => match name {
                "sqrt" => Ok(format!("sqrt({})", self.expr(receiver)?)),
                "abs" => Ok(format!("fabs({})", self.expr(receiver)?)),
                "toText" => Ok(format!("m_text_of_float({})", self.expr(receiver)?)),
                "clone" => Ok(self.expr(receiver)?),
                "hash" => Ok(format!("((int64_t)({}))", self.expr(receiver)?)),
                "isFinite" => Ok(format!("isfinite({})", self.expr(receiver)?)),
                "toInt" | "roundToInt" => {
                    let value = self.expr(receiver)?;
                    let opt = self.option_type(CType::Int);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(double value) {{\n    double {name} = {}(value);\n    if (isfinite({name}) && {name} >= -9223372036854775808.0 && {name} < 9223372036854775808.0) return m_opt_{opt}_some((int64_t){name});\n    return m_opt_{opt}_none();\n}}\n", if name == "toInt" { "trunc" } else { "round" }));
                    Ok(format!("{helper}({value})"))
                }
                "min" | "max" if args.len() == 1 => {
                    let left = self.expr(receiver)?;
                    let right = self.coerce_expr(&args[0].value, CType::Float)?;
                    let func = if name == "min" { "fmin" } else { "fmax" };
                    Ok(format!("{func}({left}, {right})"))
                }
                "clamp" if args.len() == 2 => {
                    let value = self.expr(receiver)?;
                    let min = self.coerce_expr(&args[0].value, CType::Float)?;
                    let max = self.coerce_expr(&args[1].value, CType::Float)?;
                    let helper = self.add_helper("static double @H@(double value, double min, double max) {\n    if (min > max) m_panic(m_text(\"Float.clamp needs min <= max\"));\n    return m_math_clamp(value, min, max);\n}\n".into());
                    Ok(format!("{helper}({value}, {min}, {max})"))
                }
                "equals" | "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual"
                    if args.len() == 1 =>
                {
                    let left = self.expr(receiver)?;
                    let right = self.coerce_expr(&args[0].value, CType::Float)?;
                    Ok(match name {
                        "equals" => format!("({left} == {right})"),
                        "compare" => {
                            format!("(({left}) < ({right}) ? -1 : (({left}) > ({right}) ? 1 : 0))")
                        }
                        "lessThan" => format!("({left} < {right})"),
                        "lessThanOrEqual" => format!("({left} <= {right})"),
                        "greaterThan" => format!("({left} > {right})"),
                        _ => format!("({left} >= {right})"),
                    })
                }
                _ => Err(self.unsupported("this numeric method in the native backend", span)),
            },
            CType::Bool => match name {
                "toText" => Ok(format!("m_text_of_bool({})", self.expr(receiver)?)),
                "clone" => Ok(self.expr(receiver)?),
                "equals" | "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual"
                    if args.len() == 1 =>
                {
                    let left = self.expr(receiver)?;
                    let right = self.coerce_expr(&args[0].value, CType::Bool)?;
                    Ok(match name {
                        "equals" => format!("({left} == {right})"),
                        "compare" => format!("(({left}) == ({right}) ? 0 : (({left}) ? 1 : -1))"),
                        "lessThan" => format!("(!({left}) && ({right}))"),
                        "lessThanOrEqual" => format!("(!({left}) || ({right}))"),
                        "greaterThan" => format!("(({left}) && !({right}))"),
                        _ => format!("(({left}) || !({right}))"),
                    })
                }
                _ => Err(self.unsupported(
                    &format!("the boolean method `{name}` in the native backend"),
                    span,
                )),
            },
            _ => Err(self.unsupported("method calls on this value in the native backend", span)),
        }
    }

    fn list_method_call(
        &mut self,
        receiver: &Expr,
        receiver_ty: CType,
        element: CType,
        prefix: &str,
        c_name: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let elem = self.c_type_name(element);
        let native_line = if receiver_ty == CType::TextList {
            "list->native = NULL;"
        } else {
            ""
        };
        let expect_args = |count: usize, this: &Self| -> Cg<()> {
            if args.len() != count {
                return Err(this.unsupported(
                    &format!("list method `{name}` with {} argument(s)", args.len()),
                    span,
                ));
            }
            Ok(())
        };
        match name {
            "len" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                Ok(format!("((int64_t)({recv}).len)"))
            }
            "isEmpty" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                Ok(format!("(({recv}).len == 0)"))
            }
            "push" | "add" => {
                expect_args(1, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                let value = self.coerce_expr(&args[0].value, element)?;
                Ok(format!("{prefix}_push(&({place}), {value})"))
            }
            "clear" => {
                expect_args(0, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                Ok(format!("{prefix}_clear(&({place}))"))
            }
            "pop" => {
                expect_args(0, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                let id = self.option_type(element);
                let source = format!(
                    "static mopt_{id} @H@({c_name} *list) {{\n    if (!list->len) return m_opt_{id}_none();\n    {elem} value = list->items[--list->len];\n    {native_line}\n    return m_opt_{id}_some(value);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}(&({place}))"))
            }
            "get" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let index = self.coerce_expr(&args[0].value, CType::Int)?;
                let id = self.option_type(element);
                let source = format!(
                    "static mopt_{id} @H@({c_name} list, int64_t index) {{\n    if (index >= 0 && (size_t)index < list.len) return m_opt_{id}_some(list.items[index]);\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {index})"))
            }
            "first" | "last" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                let id = self.option_type(element);
                let access = if name == "first" {
                    "list.items[0]"
                } else {
                    "list.items[list.len - 1]"
                };
                let source = format!(
                    "static mopt_{id} @H@({c_name} list) {{\n    if (list.len) return m_opt_{id}_some({access});\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv})"))
            }
            "removeAt" => {
                expect_args(1, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                let index = self.coerce_expr(&args[0].value, CType::Int)?;
                let id = self.option_type(element);
                let source = format!(
                    "static mopt_{id} @H@({c_name} *list, int64_t index) {{\n    if (index < 0 || (size_t)index >= list->len) return m_opt_{id}_none();\n    {elem} value = list->items[index];\n    for (size_t i = (size_t)index; i + 1 < list->len; i++) list->items[i] = list->items[i + 1];\n    list->len--;\n    {native_line}\n    return m_opt_{id}_some(value);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}(&({place}), {index})"))
            }
            "contains" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let value = self.coerce_expr(&args[0].value, element)?;
                Ok(format!("{prefix}_contains({recv}, {value})"))
            }
            "indexOf" | "lastIndexOf" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let value = self.coerce_expr(&args[0].value, element)?;
                let id = self.option_type(CType::Int);
                let call = if name == "indexOf" {
                    format!("{prefix}_index_of(list, needle)")
                } else {
                    format!("{prefix}_last_index_of(list, needle)")
                };
                let source = format!(
                    "static mopt_{id} @H@({c_name} list, {elem} needle) {{\n    int64_t index = {call};\n    if (index < 0) return m_opt_{id}_none();\n    return m_opt_{id}_some(index);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {value})"))
            }
            "remove" => {
                expect_args(1, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                let value = self.coerce_expr(&args[0].value, element)?;
                let removed = self
                    .for_mut_lists
                    .iter()
                    .find(|context| context.list_code == place)
                    .map(|context| format!("&({})", context.removed_flag))
                    .unwrap_or_else(|| "NULL".into());
                Ok(format!("{prefix}_remove(&({place}), {value}, {removed})"))
            }
            "insert" => {
                expect_args(2, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                let index = self.coerce_expr(&args[0].value, CType::Int)?;
                let value = self.coerce_expr(&args[1].value, element)?;
                Ok(format!("{prefix}_insert(&({place}), {index}, {value})"))
            }
            "reverse" => {
                expect_args(0, self)?;
                let (place, _) = self.lvalue_code(receiver)?;
                Ok(format!("{prefix}_reverse(&({place}))"))
            }
            "reversed" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                Ok(format!("{prefix}_reversed({recv})"))
            }
            "sort" => {
                expect_args(0, self)?;
                if !self.orderable(element) {
                    return Err(self.unsupported("sorting this list element type", span));
                }
                let (place, _) = self.lvalue_code(receiver)?;
                Ok(format!("{prefix}_sort(&({place}))"))
            }
            "sorted" => {
                expect_args(0, self)?;
                if !self.orderable(element) {
                    return Err(self.unsupported("sorting this list element type", span));
                }
                let recv = self.expr(receiver)?;
                Ok(format!("{prefix}_sorted({recv})"))
            }
            "take" | "drop" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let count = self.coerce_expr(&args[0].value, CType::Int)?;
                Ok(format!("{prefix}_{name}({recv}, {count})"))
            }
            "join" => {
                expect_args(1, self)?;
                if !self.format_supported(element) {
                    return Err(self.unsupported("joining this list element type", span));
                }
                let recv = self.expr(receiver)?;
                let separator = self.coerce_expr(&args[0].value, CType::Text)?;
                Ok(format!("{prefix}_join({recv}, {separator})"))
            }
            "forEach" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static void @H@({c_name} list, MClosure function) {{\n    void (*fn)(void *, {elem}) = (void (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) fn(function.env, list.items[i]);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "map" => {
                expect_args(1, self)?;
                let CType::Function(id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this list map callback", span));
                };
                let ret = self.fn_type(id).ret;
                let destination = self.intern_list(ret);
                let Some((_, dest_prefix, dest_name, _)) = self.list_info(destination) else {
                    return Err(self.unsupported("this list map result type", span));
                };
                let ret_c = self.c_type_name(ret);
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {dest_name} @H@({c_name} list, MClosure function) {{\n    {dest_name} out = {dest_prefix}_empty();\n    {ret_c} (*fn)(void *, {elem}) = ({ret_c} (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) {dest_prefix}_push(&out, fn(function.env, list.items[i]));\n    return out;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "filter" | "retain" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {c_name} @H@({c_name} list, MClosure function) {{\n    {c_name} out = {prefix}_empty();\n    bool (*fn)(void *, {elem}) = (bool (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) if (fn(function.env, list.items[i])) {prefix}_push(&out, list.items[i]);\n    return out;\n}}\n"
                );
                let helper = self.add_helper(source);
                if name == "retain" {
                    let (place, _) = self.lvalue_code(receiver)?;
                    Ok(format!(
                        "(({place}) = {helper}(({place}), {closure}), (void)0)"
                    ))
                } else {
                    Ok(format!("{helper}({recv}, {closure})"))
                }
            }
            "any" | "all" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let body = if name == "any" {
                    format!("if (fn(function.env, list.items[i])) return true;\n    return false;")
                } else {
                    format!("if (!fn(function.env, list.items[i])) return false;\n    return true;")
                };
                let source = format!(
                    "static bool @H@({c_name} list, MClosure function) {{\n    bool (*fn)(void *, {elem}) = (bool (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) {body}\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "find" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let id = self.option_type(element);
                let source = format!(
                    "static mopt_{id} @H@({c_name} list, MClosure function) {{\n    bool (*fn)(void *, {elem}) = (bool (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) if (fn(function.env, list.items[i])) return m_opt_{id}_some(list.items[i]);\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "findIndex" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let id = self.option_type(CType::Int);
                let source = format!(
                    "static mopt_{id} @H@({c_name} list, MClosure function) {{\n    bool (*fn)(void *, {elem}) = (bool (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) if (fn(function.env, list.items[i])) return m_opt_{id}_some((int64_t)i);\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "count" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static int64_t @H@({c_name} list, MClosure function) {{\n    bool (*fn)(void *, {elem}) = (bool (*)(void *, {elem}))function.invoke;\n    int64_t count = 0;\n    for (size_t i = 0; i < list.len; i++) if (fn(function.env, list.items[i])) count++;\n    return count;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "fold" => {
                expect_args(2, self)?;
                let CType::Function(id) = self.ty(&args[1].value)? else {
                    return Err(self.unsupported("this fold callback", span));
                };
                let ret = self.fn_type(id).ret;
                let ret_c = self.c_type_name(ret);
                let recv = self.expr(receiver)?;
                let initial = self.coerce_expr(&args[0].value, ret)?;
                let closure = self.closure_arg(&args[1], span)?;
                let source = format!(
                    "static {ret_c} @H@({c_name} list, {ret_c} initial, MClosure function) {{\n    {ret_c} acc = initial;\n    {ret_c} (*fn)(void *, {ret_c}, {elem}) = ({ret_c} (*)(void *, {ret_c}, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) acc = fn(function.env, acc, list.items[i]);\n    return acc;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {initial}, {closure})"))
            }
            "reduce" => {
                expect_args(1, self)?;
                let CType::Function(id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this reduce callback", span));
                };
                let ret = self.fn_type(id).ret;
                let ret_c = self.c_type_name(ret);
                let id_opt = self.option_type(ret);
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static mopt_{id_opt} @H@({c_name} list, MClosure function) {{\n    if (!list.len) return m_opt_{id_opt}_none();\n    {ret_c} acc = list.items[0];\n    {ret_c} (*fn)(void *, {ret_c}, {elem}) = ({ret_c} (*)(void *, {ret_c}, {elem}))function.invoke;\n    for (size_t i = 1; i < list.len; i++) acc = fn(function.env, acc, list.items[i]);\n    return m_opt_{id_opt}_some(acc);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "flatMap" => {
                expect_args(1, self)?;
                let CType::Function(id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this flatMap callback", span));
                };
                let ret = self.fn_type(id).ret;
                let Some((out_elem, out_prefix, out_name, _)) = self.list_info(ret) else {
                    return Err(self.unsupported("this flatMap callback result type", span));
                };
                let out_elem_c = self.c_type_name(out_elem);
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {out_name} @H@({c_name} list, MClosure function) {{\n    {out_name} out = {out_prefix}_empty();\n    {out_name} (*fn)(void *, {elem}) = ({out_name} (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) {{\n        {out_name} part = fn(function.env, list.items[i]);\n        for (size_t j = 0; j < part.len; j++) {out_prefix}_push(&out, ({out_elem_c})part.items[j]);\n    }}\n    return out;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "chunked" => {
                expect_args(1, self)?;
                let size = self.coerce_expr(&args[0].value, CType::Int)?;
                let recv = self.expr(receiver)?;
                let outer = self.intern_list(receiver_ty);
                let Some((_, outer_prefix, outer_name, _)) = self.list_info(outer) else {
                    return Err(self.unsupported("this chunked result type", span));
                };
                let source = format!(
                    "static {outer_name} @H@({c_name} list, int64_t size) {{\n    if (size <= 0) m_panic(m_text(\"List.chunked size must be positive\"));\n    {outer_name} out = {outer_prefix}_empty();\n    for (size_t i = 0; i < list.len; i += (size_t)size) {{\n        size_t count = (list.len - i) < (size_t)size ? (list.len - i) : (size_t)size;\n        {outer_prefix}_push(&out, {prefix}_slice(list, i, count));\n    }}\n    return out;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {size})"))
            }
            "sortBy" | "sortedBy" => {
                expect_args(1, self)?;
                let CType::Function(id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this sort callback", span));
                };
                let key_ty = self.fn_type(id).ret;
                if !self.orderable(key_ty) {
                    return Err(self.unsupported("sorting by this key type", span));
                }
                let key_c = self.c_type_name(key_ty);
                let compare = self.order_gt(key_ty, "previous_key", "current_key");
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {c_name} @H@({c_name} list, MClosure function) {{\n    {c_name} out = {prefix}_slice(list, 0, list.len);\n    {key_c} (*key)(void *, {elem}) = ({key_c} (*)(void *, {elem}))function.invoke;\n    for (size_t i = 1; i < out.len; i++) {{\n        {elem} current = out.items[i];\n        {key_c} current_key = key(function.env, current);\n        size_t j = i;\n        while (j > 0) {{\n            {elem} previous = out.items[j - 1];\n            {key_c} previous_key = key(function.env, previous);\n            if (!({compare})) break;\n            out.items[j] = previous;\n            j--;\n        }}\n        out.items[j] = current;\n    }}\n    return out;\n}}\n"
                );
                let helper = self.add_helper(source);
                if name == "sortedBy" {
                    Ok(format!("{helper}({recv}, {closure})"))
                } else {
                    let (place, _) = self.lvalue_code(receiver)?;
                    Ok(format!(
                        "(({place}) = {helper}(({place}), {closure}), (void)0)"
                    ))
                }
            }
            "iter" | "iterate" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                let iter_id = self.intern_elem(element);
                let helper = self.add_helper(format!(
                    "static miter_{iter_id} *@H@({c_name} list) {{\n    miter_{iter_id} *it = (miter_{iter_id} *)m_rt_iter_new(sizeof({elem}));\n    for (size_t i = 0; i < list.len; i++) m_rt_iter_push(it, &list.items[i]);\n    return it;\n}}\n"
                ));
                Ok(format!("{helper}({recv})"))
            }
            "toSet" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                let set_ty = self.intern_elem(element);
                let hash = self.hash_helper(element)?;
                let eq = self.eq_helper(element)?;
                let helper = self.add_helper(format!(
                    "static mset_{set_ty} *@H@({c_name} list) {{\n    mset_{set_ty} *set = (mset_{set_ty} *)m_rt_set_new(sizeof({elem}), {hash}, {eq});\n    for (size_t i = 0; i < list.len; i++) m_rt_set_add(set, &list.items[i]);\n    return set;\n}}\n"
                ));
                Ok(format!("{helper}({recv})"))
            }
            "toQueue" | "toStack" | "toDeque" => {
                expect_args(0, self)?;
                let recv = self.expr(receiver)?;
                let elem_id = self.intern_elem(element);
                let (kind_name, out_c) = match name {
                    "toQueue" => ("mqueue", format!("mqueue_{elem_id} *")),
                    "toStack" => ("mstack", format!("mstack_{elem_id} *")),
                    _ => ("mdeque", format!("mdeque_{elem_id} *")),
                };
                let helper = self.add_helper(format!(
                    "static {out_c}@H@({c_name} list) {{\n    {out_c}out = ({out_c})m_rt_deque_new(sizeof({elem}));\n    for (size_t i = 0; i < list.len; i++) m_rt_deque_push_back(out, &list.items[i]);\n    return out;\n}}\n"
                ));
                let _ = kind_name;
                Ok(format!("{helper}({recv})"))
            }
            "each" | "iterateEach" => {
                expect_args(1, self)?;
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let helper = self.add_helper(format!(
                    "static void @H@({c_name} list, MClosure function) {{\n    void (*fn)(void *, {elem}) = (void (*)(void *, {elem}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) fn(function.env, list.items[i]);\n}}\n"
                ));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            _ => Err(self.unsupported(&format!("the list method `{name}`"), span)),
        }
    }

    fn collection_method_call(
        &mut self,
        receiver: &Expr,
        receiver_ty: CType,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        match receiver_ty {
            CType::Set(id) => self.set_method_call(receiver, id, name, args, span),
            CType::Queue(id) | CType::Stack(id) | CType::Deque(id) => {
                self.deque_method_call(receiver, receiver_ty, id, name, args, span)
            }
            CType::Iterator(id) => self.iterator_method_call(receiver, id, name, args, span),
            _ => Err(self.unsupported(&format!("the method `{name}` on this value"), span)),
        }
    }

    fn set_method_call(
        &mut self,
        receiver: &Expr,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let receiver_ty = CType::Set(id);
        let elem = self.elem_types.borrow()[id];
        let elem_c = self.c_type_name(elem);
        let recv = self.expr(receiver)?;
        match name {
            "len" | "count" => Ok(format!("m_rt_set_len({recv})")),
            "isEmpty" => Ok(format!("(m_rt_set_len({recv}) == 0)")),
            "clear" => Ok(format!("(m_rt_set_clear({recv}), 0)")),
            "insert" | "add" => {
                let value = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, elem)?,
                    None => return Err(self.unsupported("Set.insert without a value", span)),
                };
                let helper = self.add_helper(format!("static bool @H@(mset_{id} *set, {elem_c} value) {{\n    return m_rt_set_add(set, &value);\n}}\n"));
                Ok(format!("{helper}({recv}, {value})"))
            }
            "contains" => {
                let value = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, elem)?,
                    None => return Err(self.unsupported("Set.contains without a value", span)),
                };
                let helper = self.add_helper(format!("static bool @H@(const mset_{id} *set, {elem_c} value) {{\n    return m_rt_set_contains(set, &value);\n}}\n"));
                Ok(format!("{helper}({recv}, {value})"))
            }
            "remove" => {
                let value = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, elem)?,
                    None => return Err(self.unsupported("Set.remove without a value", span)),
                };
                let helper = self.add_helper(format!("static bool @H@(mset_{id} *set, {elem_c} value) {{\n    return m_rt_set_remove(set, &value);\n}}\n"));
                Ok(format!("{helper}({recv}, {value})"))
            }
            "values" | "toList" | "sorted" => {
                let list_ty = self.intern_list(elem);
                let (_, prefix, list_c, _) = self.list_info(list_ty).unwrap();
                let helper = self.add_helper(format!("static {list_c} @H@(const mset_{id} *set) {{\n    {list_c} list = {prefix}_empty();\n    for (size_t i = 0; i < set->len; i++) {{\n        {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, i);\n        {prefix}_push(&list, item);\n    }}\n    return list;\n}}\n"));
                if name == "sorted" {
                    if !self.orderable(elem) {
                        return Err(self.unsupported("sorting this set element type", span));
                    }
                    Ok(format!("{prefix}_sorted({helper}({recv}))"))
                } else {
                    Ok(format!("{helper}({recv})"))
                }
            }
            "first" => {
                let opt = self.option_type(elem);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(const mset_{id} *set) {{\n    if (!set || set->len == 0) return m_opt_{opt}_none();\n    {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, 0);\n    return m_opt_{opt}_some(item);\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "union" | "intersection" | "difference" | "symmetricDifference" => {
                let other = match args.get(0) {
                    Some(a) => self.expr(&a.value)?,
                    None => return Err(self.unsupported("Set operation without a set", span)),
                };
                let hash = self.hash_helper(elem)?;
                let eq = self.eq_helper(elem)?;
                let first_op = match name {
                    "intersection" => {
                        "if (m_rt_set_find(b, item) != SIZE_MAX) m_rt_set_add(out, item);"
                    }
                    "difference" => {
                        "if (m_rt_set_find(b, item) == SIZE_MAX) m_rt_set_add(out, item);"
                    }
                    "symmetricDifference" => {
                        "if (m_rt_set_find(b, item) == SIZE_MAX) m_rt_set_add(out, item);"
                    }
                    _ => "m_rt_set_add(out, item);",
                };
                let second_op = if name == "union" || name == "symmetricDifference" {
                    "if (m_rt_set_find(a, item) != SIZE_MAX) continue; m_rt_set_add(out, item);"
                } else {
                    ""
                };
                let helper = self.add_helper(format!("static mset_{id} *@H@(mset_{id} *a, mset_{id} *b) {{\n    mset_{id} *out = (mset_{id} *)m_rt_set_new(sizeof({elem_c}), {hash}, {eq});\n    for (size_t i = 0; i < a->len; i++) {{ const void *item = m_rt_set_item_at(a, i); {first_op} }}\n    for (size_t i = 0; i < b->len; i++) {{ const void *item = m_rt_set_item_at(b, i); {second_op} }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {other})"))
            }
            "isSubsetOf" | "isSupersetOf" => {
                let other = match args.get(0) {
                    Some(a) => self.expr(&a.value)?,
                    None => return Err(self.unsupported("Set comparison without a set", span)),
                };
                let (left, right) = if name == "isSubsetOf" {
                    (recv.clone(), other)
                } else {
                    (other, recv.clone())
                };
                let helper = self.add_helper(format!("static bool @H@(const mset_{id} *a, const mset_{id} *b) {{\n    if (!a || !b) return true;\n    for (size_t i = 0; i < a->len; i++) if (m_rt_set_find(b, m_rt_set_item_at(a, i)) == SIZE_MAX) return false;\n    return true;\n}}\n"));
                Ok(format!("{helper}({left}, {right})"))
            }
            "iter" | "iterate" => {
                let iter_ty = self.intern_elem(elem);
                let (_, prefix, list_c, _) = self.list_info(self.intern_list(elem)).unwrap();
                let _ = prefix;
                let _ = list_c;
                let helper = self.add_helper(format!("static miter_{iter_ty} *@H@(const mset_{id} *set) {{\n    miter_{iter_ty} *it = (miter_{iter_ty} *)m_rt_iter_new(sizeof({elem_c}));\n    for (size_t i = 0; i < set->len; i++) m_rt_iter_push(it, m_rt_set_item_at(set, i));\n    return it;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "any" | "all" | "filter" => {
                let closure = match args.get(0) {
                    Some(a) => self.closure_arg(a, span)?,
                    None => return Err(self.unsupported("Set predicate without a closure", span)),
                };
                if name == "filter" {
                    let iter_ty = self.intern_elem(elem);
                    let helper = self.add_helper(format!("static mset_{id} *@H@(const mset_{id} *set, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    mset_{id} *out = (mset_{id} *)m_rt_set_new(sizeof({elem_c}), NULL, NULL);\n    for (size_t i = 0; i < set->len; i++) {{ {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, i); if (fn(function.env, item)) m_rt_set_add(out, &item); }}\n    (void)sizeof(miter_{iter_ty});\n    return out;\n}}\n"));
                    Ok(format!("{helper}({recv}, {closure})"))
                } else {
                    let helper = self.add_helper(format!("static bool @H@(const mset_{id} *set, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    for (size_t i = 0; i < set->len; i++) {{ {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, i); bool ok = fn(function.env, item); if ({}) return ok; }}\n    return {};\n}}\n", if name == "any" { "ok" } else { "!ok" }, if name == "any" { "false" } else { "true" }));
                    Ok(format!("{helper}({recv}, {closure})"))
                }
            }
            "fold" => {
                let init_ty = args
                    .get(0)
                    .and_then(|a| self.ty(&a.value).ok())
                    .unwrap_or(elem);
                let init_c = self.c_type_name(init_ty);
                let init = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, init_ty)?,
                    None => return Err(self.unsupported("Set.fold without an initial value", span)),
                };
                let closure = match args.get(1) {
                    Some(a) => self.closure_arg(a, span)?,
                    None => return Err(self.unsupported("Set.fold without a closure", span)),
                };
                let helper = self.add_helper(format!("static {init_c} @H@(const mset_{id} *set, {init_c} acc, MClosure function) {{\n    {init_c} (*fn)(void *, {init_c}, {elem_c}) = ({init_c} (*)(void *, {init_c}, {elem_c}))function.invoke;\n    for (size_t i = 0; i < set->len; i++) {{ {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, i); acc = fn(function.env, acc, item); }}\n    return acc;\n}}\n"));
                Ok(format!("{helper}({recv}, {init}, {closure})"))
            }
            "map" => {
                let CType::Function(fid) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this Set.map callback", span));
                };
                let ret_elem = self.fn_type(fid).ret;
                let ret_c = self.c_type_name(ret_elem);
                let out_id = self.intern_elem(ret_elem);
                let closure = self.closure_arg(&args[0], span)?;
                let helper = self.add_helper(format!("static miter_{out_id} *@H@(const mset_{id} *set, MClosure function) {{\n    {ret_c} (*fn)(void *, {elem_c}) = ({ret_c} (*)(void *, {elem_c}))function.invoke;\n    miter_{out_id} *it = (miter_{out_id} *)m_rt_iter_new(sizeof({ret_c}));\n    for (size_t i = 0; i < set->len; i++) {{ {elem_c} item = *({elem_c} const *)m_rt_set_item_at(set, i); {ret_c} mapped = fn(function.env, item); m_rt_iter_push(it, &mapped); }}\n    return it;\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            _ => Err(self.unsupported(&format!("the Set method `{name}`"), span)),
        }
    }

    fn deque_method_call(
        &mut self,
        receiver: &Expr,
        receiver_ty: CType,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let elem = self.elem_types.borrow()[id];
        let elem_c = self.c_type_name(elem);
        let kind_c = match receiver_ty {
            CType::Queue(_) => format!("mqueue_{id}"),
            CType::Stack(_) => format!("mstack_{id}"),
            _ => format!("mdeque_{id}"),
        };
        let recv = self.expr(receiver)?;
        let opt = self.option_type(elem);
        match name {
            "len" | "count" => Ok(format!("m_rt_deque_len({recv})")),
            "isEmpty" => Ok(format!("(m_rt_deque_len({recv}) == 0)")),
            "clear" => Ok(format!("(m_rt_deque_clear({recv}), 0)")),
            "enqueue" | "push" | "pushBack" | "pushFront" => {
                let value = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, elem)?,
                    None => return Err(self.unsupported("collection push without a value", span)),
                };
                let func = if name == "pushFront" {
                    "m_rt_deque_push_front"
                } else {
                    "m_rt_deque_push_back"
                };
                let helper = self.add_helper(format!("static void @H@({kind_c} *deque, {elem_c} value) {{\n    {func}(deque, &value);\n}}\n"));
                Ok(format!("({helper}({recv}, {value}), 0)"))
            }
            "dequeue" | "pop" | "popFront" | "popBack" => {
                let func = match name {
                    "popBack" | "pop" => "m_rt_deque_pop_back",
                    _ => "m_rt_deque_pop_front",
                };
                let helper = self.add_helper(format!("static mopt_{opt} @H@({kind_c} *deque) {{\n    {elem_c} out; memset(&out, 0, sizeof(out));\n    if ({func}(deque, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "front" | "back" | "peek" => {
                let from_back =
                    name == "back" || (name == "peek" && matches!(receiver_ty, CType::Stack(_)));
                let index = if from_back {
                    "(m_rt_deque_len(deque) - 1)".to_string()
                } else {
                    "0".to_string()
                };
                let helper = self.add_helper(format!("static mopt_{opt} @H@({kind_c} *deque) {{\n    if (m_rt_deque_len(deque) == 0) return m_opt_{opt}_none();\n    {elem_c} out; memset(&out, 0, sizeof(out));\n    m_rt_deque_get(deque, (size_t)({index}), &out);\n    return m_opt_{opt}_some(out);\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "contains" => {
                let value = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, elem)?,
                    None => {
                        return Err(self.unsupported("collection contains without a value", span))
                    }
                };
                let eq = self.eq_helper(elem)?;
                let helper = self.add_helper(format!("static bool @H@(const {kind_c} *deque, {elem_c} wanted) {{\n    for (size_t i = 0; i < m_rt_deque_len(deque); i++) {{ const void *at = m_rt_deque_at(deque, i); if ({eq}(at, &wanted)) return true; }}\n    return false;\n}}\n"));
                Ok(format!("{helper}({recv}, {value})"))
            }
            "values" | "toList" => {
                let list_ty = self.intern_list(elem);
                let (_, prefix, list_c, _) = self.list_info(list_ty).unwrap();
                let helper = self.add_helper(format!("static {list_c} @H@(const {kind_c} *deque) {{\n    {list_c} list = {prefix}_empty();\n    for (size_t i = 0; i < m_rt_deque_len(deque); i++) {{ {elem_c} item = *({elem_c} const *)m_rt_deque_at(deque, i); {prefix}_push(&list, item); }}\n    return list;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "iter" | "iterate" => {
                let iter_ty = self.intern_elem(elem);
                let helper = self.add_helper(format!("static miter_{iter_ty} *@H@(const {kind_c} *deque) {{\n    miter_{iter_ty} *it = (miter_{iter_ty} *)m_rt_iter_new(sizeof({elem_c}));\n    for (size_t i = 0; i < m_rt_deque_len(deque); i++) m_rt_iter_push(it, m_rt_deque_at(deque, i));\n    return it;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            _ => Err(self.unsupported(&format!("the collection method `{name}`"), span)),
        }
    }

    fn iterator_method_call(
        &mut self,
        receiver: &Expr,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let elem = self.elem_types.borrow()[id];
        let elem_c = self.c_type_name(elem);
        let opt = self.option_type(elem);
        let recv = self.expr(receiver)?;
        let closure_fn = |this: &mut Self, args: &[Arg], index: usize| -> Cg<(String, String)> {
            let closure = match args.get(index) {
                Some(a) => this.closure_arg(a, span)?,
                None => return Err(this.unsupported("iterator callback without a closure", span)),
            };
            Ok((closure, String::new()))
        };
        match name {
            "iter" | "iterate" => Ok(recv),
            "next" | "peek" => {
                let func = if name == "next" {
                    "m_rt_iter_next"
                } else {
                    "m_rt_iter_peek"
                };
                let helper = self.add_helper(format!("static mopt_{opt} @H@(miter_{id} *it) {{\n    {elem_c} out; memset(&out, 0, sizeof(out));\n    if ({func}(it, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "toList" | "collect" => {
                let list_ty = self.intern_list(elem);
                let (_, prefix, list_c, _) = self.list_info(list_ty).unwrap();
                let helper = self.add_helper(format!("static {list_c} @H@(miter_{id} *it) {{\n    {list_c} list = {prefix}_empty();\n    for (size_t i = it->cursor; i < it->len; i++) {{ {elem_c} item = *({elem_c} const *)m_rt_iter_item_at(it, i); {prefix}_push(&list, item); }}\n    it->cursor = it->len;\n    return list;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "sum" => {
                let zero = match elem {
                    CType::Float => "0.0",
                    _ => "0",
                };
                let helper = self.add_helper(format!("static {elem_c} @H@(miter_{id} *it) {{\n    {elem_c} total = {zero};\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) total += item;\n    return total;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "count" => {
                let helper = self.add_helper(format!("static int64_t @H@(miter_{id} *it) {{\n    int64_t count = m_rt_iter_remaining(it);\n    it->cursor = it->len;\n    return count;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "toSet" => {
                let set_id = self.intern_elem(elem);
                let hash = self.hash_helper(elem)?;
                let eq = self.eq_helper(elem)?;
                let helper = self.add_helper(format!("static mset_{set_id} *@H@(miter_{id} *it) {{\n    mset_{set_id} *set = (mset_{set_id} *)m_rt_set_new(sizeof({elem_c}), {hash}, {eq});\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) m_rt_set_add(set, &item);\n    return set;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "join" => {
                let sep = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, CType::Text)?,
                    None => return Err(self.unsupported("Iterator.join without a separator", span)),
                };
                let fmt = self
                    .format_expr(elem, "item")
                    .ok_or_else(|| self.unsupported("joining this iterator element type", span))?;
                let helper = self.add_helper(format!("static MStr *@H@(miter_{id} *it, MStr *separator) {{\n    MStr *out = m_text(\"\"); bool first = true; {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ if (!first) out = m_concat(out, separator); out = m_concat(out, {fmt}); first = false; }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {sep})"))
            }
            "map" => {
                let CType::Function(fid) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this iterator map callback", span));
                };
                let ret = self.fn_type(fid).ret;
                let ret_c = self.c_type_name(ret);
                let out_id = self.intern_elem(ret);
                let closure = self.closure_arg(&args[0], span)?;
                let helper = self.add_helper(format!("static miter_{out_id} *@H@(miter_{id} *it, MClosure function) {{\n    {ret_c} (*fn)(void *, {elem_c}) = ({ret_c} (*)(void *, {elem_c}))function.invoke;\n    miter_{out_id} *out = (miter_{out_id} *)m_rt_iter_new(sizeof({ret_c}));\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ {ret_c} mapped = fn(function.env, item); m_rt_iter_push(out, &mapped); }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "filter" | "takeWhile" => {
                let closure = self.closure_arg(&args[0], span)?;
                let stop_condition = if name == "filter" {
                    "if (keep)"
                } else {
                    "if (!keep) break;"
                };
                let action = if name == "filter" {
                    "if (keep) m_rt_iter_push(out, &item);"
                } else {
                    "m_rt_iter_push(out, &item);"
                };
                let helper = self.add_helper(format!("static miter_{id} *@H@(miter_{id} *it, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    miter_{id} *out = (miter_{id} *)m_rt_iter_new(sizeof({elem_c}));\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ bool keep = fn(function.env, item); {stop_condition} {action} }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "take" => {
                let n = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, CType::Int)?,
                    None => return Err(self.unsupported("Iterator.take without a count", span)),
                };
                let helper = self.add_helper(format!("static miter_{id} *@H@(miter_{id} *it, int64_t count) {{\n    miter_{id} *out = (miter_{id} *)m_rt_iter_new(sizeof({elem_c}));\n    {elem_c} item; int64_t taken = 0;\n    while (taken < count && m_rt_iter_next(it, &item)) {{ m_rt_iter_push(out, &item); taken++; }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {n})"))
            }
            "skip" => {
                let n = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, CType::Int)?,
                    None => return Err(self.unsupported("Iterator.skip without a count", span)),
                };
                let helper = self.add_helper(format!("static miter_{id} *@H@(miter_{id} *it, int64_t count) {{\n    miter_{id} *out = (miter_{id} *)m_rt_iter_new(sizeof({elem_c}));\n    {elem_c} item; int64_t skipped = 0;\n    while (m_rt_iter_next(it, &item)) {{ if (skipped < count) {{ skipped++; continue; }} m_rt_iter_push(out, &item); }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {n})"))
            }
            "fold" => {
                let init_ty = args
                    .get(0)
                    .and_then(|a| self.ty(&a.value).ok())
                    .unwrap_or(elem);
                let init_c = self.c_type_name(init_ty);
                let init = match args.get(0) {
                    Some(a) => self.coerce_expr(&a.value, init_ty)?,
                    None => {
                        return Err(self.unsupported("Iterator.fold without an initial value", span))
                    }
                };
                let closure = match args.get(1) {
                    Some(a) => self.closure_arg(a, span)?,
                    None => return Err(self.unsupported("Iterator.fold without a closure", span)),
                };
                let helper = self.add_helper(format!("static {init_c} @H@(miter_{id} *it, {init_c} acc, MClosure function) {{\n    {init_c} (*fn)(void *, {init_c}, {elem_c}) = ({init_c} (*)(void *, {init_c}, {elem_c}))function.invoke;\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) acc = fn(function.env, acc, item);\n    return acc;\n}}\n"));
                Ok(format!("{helper}({recv}, {init}, {closure})"))
            }
            "reduce" => {
                let closure = match args.get(0) {
                    Some(a) => self.closure_arg(a, span)?,
                    None => return Err(self.unsupported("Iterator.reduce without a closure", span)),
                };
                let helper = self.add_helper(format!("static mopt_{opt} @H@(miter_{id} *it, MClosure function) {{\n    {elem_c} (*fn)(void *, {elem_c}, {elem_c}) = ({elem_c} (*)(void *, {elem_c}, {elem_c}))function.invoke;\n    {elem_c} item;\n    if (!m_rt_iter_next(it, &item)) return m_opt_{opt}_none();\n    {elem_c} acc = item;\n    while (m_rt_iter_next(it, &item)) acc = fn(function.env, acc, item);\n    return m_opt_{opt}_some(acc);\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "any" | "all" | "find" => {
                let closure = self.closure_arg(&args[0], span)?;
                if name == "find" {
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(miter_{id} *it, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) if (fn(function.env, item)) return m_opt_{opt}_some(item);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv}, {closure})"))
                } else {
                    let helper = self.add_helper(format!("static bool @H@(miter_{id} *it, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ bool ok = fn(function.env, item); if ({}) return ok; }}\n    return {};\n}}\n", if name == "any" { "ok" } else { "!ok" }, if name == "any" { "false" } else { "true" }));
                    Ok(format!("{helper}({recv}, {closure})"))
                }
            }
            "findIndex" => {
                let closure = self.closure_arg(&args[0], span)?;
                let opti = self.option_type(CType::Int);
                let helper = self.add_helper(format!("static mopt_{opti} @H@(miter_{id} *it, MClosure function) {{\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    int64_t index = 0; {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ if (fn(function.env, item)) return m_opt_{opti}_some(index); index++; }}\n    return m_opt_{opti}_none();\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "each" | "forEach" => {
                let closure = self.closure_arg(&args[0], span)?;
                let helper = self.add_helper(format!("static void @H@(miter_{id} *it, MClosure function) {{\n    void (*fn)(void *, {elem_c}) = (void (*)(void *, {elem_c}))function.invoke;\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) fn(function.env, item);\n}}\n"));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "enumerate" => {
                let idx = self
                    .find_tuple_struct(&[CType::Int, elem])
                    .ok_or_else(|| self.unsupported("the enumerate tuple type", span))?;
                let tuple_c = self.structs[idx].c_name.clone();
                let tuple_ty = CType::Struct(idx);
                let out_id = self.intern_elem(tuple_ty);
                let helper = self.add_helper(format!("static miter_{out_id} *@H@(miter_{id} *it) {{\n    miter_{out_id} *out = (miter_{out_id} *)m_rt_iter_new(sizeof({tuple_c}));\n    {elem_c} item; int64_t index = 0;\n    while (m_rt_iter_next(it, &item)) {{ {tuple_c} tuple; memset(&tuple, 0, sizeof(tuple)); tuple.f0 = index++; tuple.f1 = item; m_rt_iter_push(out, &tuple); }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "zip" => {
                let other_ty = match args.get(0) {
                    Some(a) => self.expr(&a.value)?,
                    None => return Err(self.unsupported("Iterator.zip without an iterator", span)),
                };
                let CType::Iterator(other_id) = self
                    .expr_type_robust(&args[0].value)
                    .or_else(|| self.ty(&args[0].value).ok())
                    .ok_or_else(|| {
                        self.unsupported("Iterator.zip needs an iterator argument", span)
                    })?
                else {
                    return Err(self.unsupported("Iterator.zip needs an iterator argument", span));
                };
                let other_elem = self.elem_types.borrow()[other_id];
                let other_c = self.c_type_name(other_elem);
                let idx = self
                    .find_tuple_struct(&[elem, other_elem])
                    .ok_or_else(|| self.unsupported("the zip tuple type", span))?;
                let tuple_c = self.structs[idx].c_name.clone();
                let tuple_ty = CType::Struct(idx);
                let out_id = self.intern_elem(tuple_ty);
                let helper = self.add_helper(format!("static miter_{out_id} *@H@(miter_{id} *a, miter_{other_id} *b) {{\n    miter_{out_id} *out = (miter_{out_id} *)m_rt_iter_new(sizeof({tuple_c}));\n    {elem_c} left; {other_c} right;\n    while (m_rt_iter_next(a, &left) && m_rt_iter_next(b, &right)) {{ {tuple_c} tuple; memset(&tuple, 0, sizeof(tuple)); tuple.f0 = left; tuple.f1 = right; m_rt_iter_push(out, &tuple); }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {other_ty})"))
            }
            "chain" => {
                let other_ty = match args.get(0) {
                    Some(a) => self.expr(&a.value)?,
                    None => {
                        return Err(self.unsupported("Iterator.chain without an iterator", span))
                    }
                };
                let CType::Iterator(other_id) = self
                    .expr_type_robust(&args[0].value)
                    .or_else(|| self.ty(&args[0].value).ok())
                    .ok_or_else(|| {
                        self.unsupported("Iterator.chain needs an iterator argument", span)
                    })?
                else {
                    return Err(self.unsupported("Iterator.chain needs an iterator argument", span));
                };
                let helper = self.add_helper(format!("static miter_{id} *@H@(miter_{id} *a, miter_{other_id} *b) {{\n    miter_{id} *out = (miter_{id} *)m_rt_iter_new(sizeof({elem_c}));\n    {elem_c} item;\n    while (m_rt_iter_next(a, &item)) m_rt_iter_push(out, &item);\n    while (m_rt_iter_next(b, &item)) m_rt_iter_push(out, &item);\n    return out;\n}}\n"));
                Ok(format!("{helper}({recv}, {other_ty})"))
            }
            "flatMap" => {
                let CType::Function(fid) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this iterator flatMap callback", span));
                };
                let ret = self.fn_type(fid).ret;
                let (inner_elem, list_c, list_prefix) =
                    if let Some((inner, pre, cn, _)) = self.list_info(ret) {
                        (inner, cn, pre)
                    } else {
                        (elem, String::new(), String::new())
                    };
                let inner_id = self.intern_elem(inner_elem);
                let closure = self.closure_arg(&args[0], span)?;
                let helper = self.add_helper(format!("static miter_{inner_id} *@H@(miter_{id} *it, MClosure function) {{\n    {list_c} (*fn)(void *, {elem_c}) = ({list_c} (*)(void *, {elem_c}))function.invoke;\n    miter_{inner_id} *out = (miter_{inner_id} *)m_rt_iter_new(sizeof({}));\n    {elem_c} item;\n    while (m_rt_iter_next(it, &item)) {{ {list_c} part = fn(function.env, item); for (size_t i = 0; i < part.len; i++) m_rt_iter_push(out, &part.items[i]); }}\n    return out;\n}}\n", self.c_type_name(inner_elem)));
                Ok(format!("{helper}({recv}, {closure})"))
            }
            _ => Err(self.unsupported(&format!("the Iterator method `{name}`"), span)),
        }
    }

    fn capability_method_call(
        &mut self,
        kind: CapKind,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(
                    &format!("capability method `{name}` argument {index}"),
                    span,
                )),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(
                    &format!("capability method `{name}` argument {index}"),
                    span,
                )),
            }
        };
        let io = self.io_error_ty().unwrap();
        let io_from = "m_rt_gen_io_error(error)".to_string();
        match kind {
            CapKind::Args => match name {
                "len" => Ok("m_rt_args_len()".into()),
                "all" => Ok("m_rt_args_all()".into()),
                "isEmpty" => Ok("m_rt_args_is_empty()".into()),
                "contains" => {
                    let needle = text_arg(self, 0)?;
                    Ok(format!("m_rt_args_contains({needle})"))
                }
                "get" | "first" | "elementsFirst" => {
                    let opt = self.option_type(CType::Text);
                    let source = format!(
                        "static mopt_{opt} @H@(int64_t index) {{\n    MStr *out = NULL;\n    if (m_rt_args_get(index, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"
                    );
                    let helper = self.add_helper(source);
                    if name == "get" {
                        let index = int_arg(self, 0)?;
                        Ok(format!("{helper}({index})"))
                    } else {
                        Ok(format!("{helper}(0)"))
                    }
                }
                _ => Err(self.unsupported(&format!("the Args method `{name}`"), span)),
            },
            CapKind::Assets => match name {
                "entries" => Ok("m_rt_assets_entries()".into()),
                "exists" => {
                    let path = text_arg(self, 0)?;
                    Ok(format!("m_rt_assets_exists({path})"))
                }
                "readText" => {
                    let path = text_arg(self, 0)?;
                    let id = self.result_type(CType::Text, io);
                    let helper = self.add_res_helper(
                        id,
                        "MStr *path",
                        &format!("    MRtIoError error = {{0}}; MStr *out = NULL;\n    if (m_rt_assets_read_text(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"),
                    );
                    Ok(format!("{helper}({path})"))
                }
                "readBytes" => {
                    let path = text_arg(self, 0)?;
                    let id = self.result_type(CType::IntList, io);
                    let helper = self.add_res_helper(
                        id,
                        "MStr *path",
                        &format!("    MRtIoError error = {{0}}; MIntList out = {{0}};\n    if (m_rt_assets_read_bytes(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"),
                    );
                    Ok(format!("{helper}({path})"))
                }
                _ => Err(self.unsupported(&format!("the Assets method `{name}`"), span)),
            },
            CapKind::Env => match name {
                "get" => {
                    let key = text_arg(self, 0)?;
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!(
                        "static mopt_{opt} @H@(MStr *name) {{\n    MStr *out = NULL;\n    if (m_rt_env_get(name, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"
                    ));
                    Ok(format!("{helper}({key})"))
                }
                "getOrElse" => {
                    let key = text_arg(self, 0)?;
                    let fallback = text_arg(self, 1)?;
                    let helper = self.add_helper(
                        "static MStr *@H@(MStr *name, MStr *fallback) {\n    MStr *out = NULL;\n    if (m_rt_env_get(name, &out)) return out;\n    return fallback;\n}\n".into(),
                    );
                    Ok(format!("{helper}({key}, {fallback})"))
                }
                "contains" => {
                    let key = text_arg(self, 0)?;
                    Ok(format!("m_rt_env_contains({key})"))
                }
                "entries" => {
                    if let Some(list_ty) =
                        self.method_result_type(CType::Capability(CapKind::Env), "entries", args)
                    {
                        if let Some((elem_ty, prefix, list_c, _)) = self.list_info(list_ty) {
                            let elem_c = self.c_type_name(elem_ty);
                            let helper = self.add_helper(format!(
                                "static {list_c} @H@(void) {{\n    m_rt_env_refresh();\n    {list_c} list = {prefix}_empty();\n    size_t count = m_rt_env_count();\n    for (size_t i = 0; i < count; i++) {{\n        {elem_c} entry; memset(&entry, 0, sizeof(entry));\n        entry.f0 = m_rt_env_key_at(i);\n        entry.f1 = m_rt_env_value_at(i);\n        {prefix}_push(&list, entry);\n    }}\n    return list;\n}}\n"
                            ));
                            return Ok(format!("{helper}()"));
                        }
                    }
                    Err(self.unsupported("Env.entries without a Text tuple type", span))
                }
                _ => Err(self.unsupported(&format!("the Env method `{name}`"), span)),
            },
            CapKind::System => match name {
                "osName" => Ok("m_rt_sys_os_name()".into()),
                "arch" => Ok("m_rt_sys_arch()".into()),
                "family" => Ok("m_rt_sys_family()".into()),
                "pathSeparator" => Ok("m_rt_sys_path_separator()".into()),
                "lineSeparator" => Ok("m_rt_sys_line_separator()".into()),
                "tempDir" => Ok("m_rt_sys_temp_dir()".into()),
                "cpuCount" => Ok("m_rt_sys_cpu_count()".into()),
                "processId" => Ok("m_rt_sys_process_id()".into()),
                "executablePath" => {
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!(
                        "static mopt_{opt} @H@(void) {{\n    MStr *out = NULL;\n    if (m_rt_sys_executable_path(&out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"
                    ));
                    Ok(format!("{helper}()"))
                }
                "currentDir" => {
                    let id = self.result_type(CType::Text, io);
                    let helper = self.add_res_helper(
                        id,
                        "void",
                        &format!("    MRtIoError error = {{0}}; MStr *out = NULL;\n    if (m_rt_sys_current_dir(&out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"),
                    );
                    Ok(format!("{helper}()"))
                }
                _ => Err(self.unsupported(&format!("the System method `{name}`"), span)),
            },
            CapKind::Clock => match name {
                "nowMillis" => Ok("m_rt_clock_now_millis()".into()),
                "monotonicMillis" => Ok("m_rt_clock_monotonic_millis()".into()),
                "nowSeconds" => Ok("(m_rt_clock_now_millis() / 1000)".into()),
                "sleep" => {
                    let millis = int_arg(self, 0)?;
                    Ok(format!("m_rt_clock_sleep({millis})"))
                }
                _ => Err(self.unsupported(&format!("the Clock method `{name}`"), span)),
            },
            CapKind::Stdin => match name {
                "readLine" => {
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!(
                        "static mopt_{opt} @H@(void) {{\n    bool present = false;\n    MStr *line = m_rt_io_read_line(&present);\n    if (present) return m_opt_{opt}_some(line);\n    return m_opt_{opt}_none();\n}}\n"
                    ));
                    Ok(format!("{helper}()"))
                }
                "readAll" => Ok("m_rt_io_read_all()".into()),
                "readText" => {
                    let id = self.result_type(CType::Text, io);
                    let helper = self.add_res_helper(
                        id,
                        "void",
                        &format!("    MStr *text = m_rt_io_read_all();\n    if (m_rt_utf8_valid(text->data, text->len)) return m_res_{id}_ok(text);\n    MRtIoError error = {{0}};\n    m_rt_io_set_other(&error, \"stream did not contain valid UTF-8\");\n    return m_res_{id}_err({io_from});"),
                    );
                    Ok(format!("{helper}()"))
                }
                _ => Err(self.unsupported(&format!("the Stdin method `{name}`"), span)),
            },
            CapKind::Stdout | CapKind::Stderr => {
                let is_err = kind == CapKind::Stderr;
                match name {
                    "write" => {
                        let text = text_arg(self, 0)?;
                        let func = if is_err {
                            "m_rt_stderr_write"
                        } else {
                            "m_rt_stdout_write"
                        };
                        Ok(format!("{func}({text})"))
                    }
                    "writeLine" => {
                        let text = text_arg(self, 0)?;
                        let func = if is_err {
                            "m_rt_stderr_writeln"
                        } else {
                            "m_rt_stdout_writeln"
                        };
                        Ok(format!("{func}({text})"))
                    }
                    "flush" => Ok("m_rt_stdout_flush()".into()),
                    _ => {
                        Err(self.unsupported(&format!("the standard stream method `{name}`"), span))
                    }
                }
            }
            CapKind::Fs => self.fs_method_call(name, args, span),
        }
    }

    fn fs_method_call(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("Fs.{name} argument {index}"), span)),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("Fs.{name} argument {index}"), span)),
            }
        };
        let io = self.io_error_ty().unwrap();
        let io_from = "m_rt_gen_io_error(error)";
        match name {
            "readText" => {
                let path = text_arg(self, 0)?;
                let id = self.result_type(CType::Text, io);
                let helper = self.add_res_helper(id, "MStr *path", &format!("    MRtIoError error = {{0}}; MStr *out = NULL;\n    if (m_rt_fs_read_text(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            "readBytes" => {
                let path = text_arg(self, 0)?;
                let id = self.result_type(CType::IntList, io);
                let helper = self.add_res_helper(id, "MStr *path", &format!("    MRtIoError error = {{0}}; MIntList out = {{0}};\n    if (m_rt_fs_read_bytes(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            "writeText" | "appendText" => {
                let path = text_arg(self, 0)?;
                let contents = text_arg(self, 1)?;
                let id = self.result_type(CType::Unit, io);
                let func = if name == "writeText" {
                    "m_rt_fs_write_text"
                } else {
                    "m_rt_fs_append_text"
                };
                let helper = self.add_res_helper(id, "MStr *path, MStr *contents", &format!("    MRtIoError error = {{0}};\n    if ({func}(path, contents, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path}, {contents})"))
            }
            "writeBytes" => {
                let path = text_arg(self, 0)?;
                let bytes = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => return Err(self.unsupported("Fs.writeBytes argument 1", span)),
                };
                let id = self.result_type(CType::Unit, io);
                let helper = self.add_res_helper(id, "MStr *path, MIntList bytes", &format!("    MRtIoError error = {{0}};\n    if (m_rt_fs_write_bytes(path, bytes, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path}, {bytes})"))
            }
            "exists" | "isFile" | "isDir" | "isSymlink" | "isReadOnly" => {
                let path = text_arg(self, 0)?;
                let func = match name {
                    "exists" => "m_rt_fs_exists",
                    "isFile" => "m_rt_fs_is_file",
                    "isDir" => "m_rt_fs_is_dir",
                    "isSymlink" => "m_rt_fs_is_symlink",
                    _ => "m_rt_fs_is_read_only",
                };
                Ok(format!("{func}({path})"))
            }
            "createDir" | "createDirAll" | "removeFile" | "removeDir" | "removeDirAll"
            | "rename" => {
                let path = text_arg(self, 0)?;
                if name == "rename" {
                    let to = text_arg(self, 1)?;
                    let id = self.result_type(CType::Unit, io);
                    let helper = self.add_res_helper(id, "MStr *from, MStr *to", &format!("    MRtIoError error = {{0}};\n    if (m_rt_fs_rename(from, to, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                    return Ok(format!("{helper}({path}, {to})"));
                }
                let (func, arg_ty) = match name {
                    "createDir" => ("m_rt_fs_create_dir", "MStr *path"),
                    "createDirAll" => ("m_rt_fs_create_dir_all", "MStr *path"),
                    "removeFile" => ("m_rt_fs_remove_file", "MStr *path"),
                    "removeDir" => ("m_rt_fs_remove_dir", "MStr *path"),
                    _ => ("m_rt_fs_remove_dir_all", "MStr *path"),
                };
                let id = self.result_type(CType::Unit, io);
                let helper = self.add_res_helper(id, arg_ty, &format!("    MRtIoError error = {{0}};\n    if ({func}(path, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            "copy" | "symlink" => {
                let from = text_arg(self, 0)?;
                let to = text_arg(self, 1)?;
                let id = self.result_type(CType::Unit, io);
                let func = if name == "copy" {
                    "m_rt_fs_copy"
                } else {
                    "m_rt_fs_symlink"
                };
                let helper = self.add_res_helper(id, "MStr *from, MStr *to", &format!("    MRtIoError error = {{0}};\n    if ({func}(from, to, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({from}, {to})"))
            }
            "setReadOnly" => {
                let path = text_arg(self, 0)?;
                let read_only = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Bool)?,
                    None => return Err(self.unsupported("Fs.setReadOnly argument 1", span)),
                };
                let id = self.result_type(CType::Unit, io);
                let helper = self.add_res_helper(id, "MStr *path, bool read_only", &format!("    MRtIoError error = {{0}};\n    if (m_rt_fs_set_read_only(path, read_only, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path}, {read_only})"))
            }
            "listDir" | "walk" => {
                let path = text_arg(self, 0)?;
                let id = self.result_type(CType::TextList, io);
                let func = if name == "listDir" {
                    "m_rt_fs_list_dir"
                } else {
                    "m_rt_fs_walk"
                };
                let helper = self.add_res_helper(id, "MStr *path", &format!("    MRtIoError error = {{0}}; MStrList out = m_text_list(0, NULL);\n    if ({func}(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            "size" | "modifiedMillis" => {
                let path = text_arg(self, 0)?;
                let id = self.result_type(CType::Int, io);
                let func = if name == "size" {
                    "m_rt_fs_size"
                } else {
                    "m_rt_fs_modified_millis"
                };
                let helper = self.add_res_helper(id, "MStr *path", &format!("    MRtIoError error = {{0}}; int64_t out = 0;\n    if ({func}(path, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            "openRead" | "openWrite" | "openAppend" => {
                let path = text_arg(self, 0)?;
                let id = self.result_type(CType::File, io);
                let func = match name {
                    "openRead" => "m_rt_file_open_read",
                    "openWrite" => "m_rt_file_open_write",
                    _ => "m_rt_file_open_append",
                };
                let helper = self.add_res_helper(id, "MStr *path", &format!("    MRtIoError error = {{0}}; MRFile *file = NULL;\n    if ({func}(path, &file, &error)) return m_res_{id}_ok(file);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({path})"))
            }
            _ => Err(self.unsupported(&format!("the Fs method `{name}`"), span)),
        }
    }

    fn file_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let file = self.expr(receiver)?;
        let io = self.io_error_ty().unwrap();
        let io_from = "m_rt_gen_io_error(error)";
        match name {
            "isClosed" => Ok(format!("m_rt_file_is_closed({file})")),
            "readLine" => {
                let opt = self.option_type(CType::Text);
                let id = self.result_type(CType::Option(opt), io);
                let helper = self.add_res_helper(id, "MRFile *file", &format!("    MRtIoError error = {{0}}; MStr *line = NULL;\n    int status = m_rt_file_read_line(file, &line, &error);\n    if (status < 0) return m_res_{id}_err({io_from});\n    if (status == 0) return m_res_{id}_ok(m_opt_{opt}_none());\n    return m_res_{id}_ok(m_opt_{opt}_some(line));"));
                Ok(format!("{helper}({file})"))
            }
            "readAll" => {
                let id = self.result_type(CType::Text, io);
                let helper = self.add_res_helper(id, "MRFile *file", &format!("    MRtIoError error = {{0}}; MStr *out = NULL;\n    if (m_rt_file_read_all(file, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({file})"))
            }
            "readBytes" => {
                let max = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("File.readBytes without a count", span)),
                };
                let id = self.result_type(CType::IntList, io);
                let helper = self.add_res_helper(id, "MRFile *file, int64_t max", &format!("    MRtIoError error = {{0}}; MIntList out = {{0}};\n    if (m_rt_file_read_bytes(file, max, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({file}, {max})"))
            }
            "write" | "writeLine" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("File.write without text", span)),
                };
                let id = self.result_type(CType::Unit, io);
                let func = if name == "write" {
                    "m_rt_file_write"
                } else {
                    "m_rt_file_write_line"
                };
                let helper = self.add_res_helper(id, "MRFile *file, MStr *text", &format!("    MRtIoError error = {{0}};\n    if ({func}(file, text, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({file}, {text})"))
            }
            "writeBytes" => {
                let bytes = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => return Err(self.unsupported("File.writeBytes without bytes", span)),
                };
                let id = self.result_type(CType::Unit, io);
                let helper = self.add_res_helper(id, "MRFile *file, MIntList bytes", &format!("    MRtIoError error = {{0}};\n    if (m_rt_file_write_bytes(file, bytes, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({file}, {bytes})"))
            }
            "flush" | "close" => {
                let id = self.result_type(CType::Unit, io);
                let func = if name == "flush" {
                    "m_rt_file_flush"
                } else {
                    "m_rt_file_close"
                };
                let helper = self.add_res_helper(id, "MRFile *file", &format!("    MRtIoError error = {{0}};\n    if ({func}(file, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({io_from});"));
                Ok(format!("{helper}({file})"))
            }
            _ => Err(self.unsupported(&format!("the File method `{name}`"), span)),
        }
    }

    fn map_method_call(
        &mut self,
        receiver: &Expr,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let (key_ty, value_ty) = self.map_types.borrow()[id];
        let map = self.expr(receiver)?;
        match name {
            "len" | "count" => Ok(format!("m_rt_map_len({map})")),
            "isEmpty" => Ok(format!("(m_rt_map_len({map}) == 0)")),
            "clear" => Ok(format!("(m_rt_map_clear({map}), 0)")),
            "insert" => {
                let key = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, key_ty)?,
                    None => return Err(self.unsupported("Map.insert without a key", span)),
                };
                let value = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, value_ty)?,
                    None => return Err(self.unsupported("Map.insert without a value", span)),
                };
                let setter = self.map_set_helper(id)?;
                Ok(format!("({setter}({map}, {key}, {value}), 0)"))
            }
            "get" => {
                let key = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, key_ty)?,
                    None => return Err(self.unsupported("Map.get without a key", span)),
                };
                let lookup = self.map_lookup_helper(id)?;
                Ok(format!("{lookup}({map}, {key})"))
            }
            "getOrElse" => {
                let key = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, key_ty)?,
                    None => return Err(self.unsupported("Map.getOrElse without a key", span)),
                };
                let fallback = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, value_ty)?,
                    None => return Err(self.unsupported("Map.getOrElse without a default", span)),
                };
                let lookup = self.map_lookup_helper(id)?;
                let opt = self.option_type(value_ty);
                Ok(format!(
                    "m_opt_{opt}_or({lookup}({map}, {key}), {fallback})"
                ))
            }
            "contains" | "containsKey" => {
                let key = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, key_ty)?,
                    None => return Err(self.unsupported("Map.containsKey without a key", span)),
                };
                let key_c = self.c_type_name(key_ty);
                let helper = self.add_helper(format!("static bool @H@(const mmap_{id} *map, {key_c} key) {{\n    return m_rt_map_find(map, &key) != SIZE_MAX;\n}}\n"));
                Ok(format!("{helper}({map}, {key})"))
            }
            "containsValue" => {
                let wanted = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, value_ty)?,
                    None => return Err(self.unsupported("Map.containsValue without a value", span)),
                };
                let value_c = self.c_type_name(value_ty);
                let eq = self.eq_helper(value_ty)?;
                let helper = self.add_helper(format!("static bool @H@(const mmap_{id} *map, {value_c} wanted) {{\n    for (size_t i = 0; i < map->len; i++) {{\n        const void *candidate = m_rt_map_value_at(map, i);\n        if ({eq}(candidate, &wanted)) return true;\n    }}\n    return false;\n}}\n"));
                Ok(format!("{helper}({map}, {wanted})"))
            }
            "remove" => {
                let key = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, key_ty)?,
                    None => return Err(self.unsupported("Map.remove without a key", span)),
                };
                let key_c = self.c_type_name(key_ty);
                let value_c = self.c_type_name(value_ty);
                let opt = self.option_type(value_ty);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(mmap_{id} *map, {key_c} key) {{\n    {value_c} out; memset(&out, 0, sizeof(out));\n    if (!m_rt_map_get(map, &key, &out)) return m_opt_{opt}_none();\n    m_rt_map_remove(map, &key);\n    return m_opt_{opt}_some(out);\n}}\n"));
                Ok(format!("{helper}({map}, {key})"))
            }
            "keys" | "values" => {
                let elem = if name == "keys" { key_ty } else { value_ty };
                let list_ty = self.intern_list(elem);
                let (_, prefix, list_c, _) = self.list_info(list_ty).unwrap();
                let elem_c = self.c_type_name(elem);
                let accessor = if name == "keys" {
                    "m_rt_map_key_at"
                } else {
                    "m_rt_map_value_at"
                };
                let helper = self.add_helper(format!("static {list_c} @H@(const mmap_{id} *map) {{\n    {list_c} list = {prefix}_empty();\n    for (size_t i = 0; i < map->len; i++) {{\n        const void *at = {accessor}(map, i);\n        {elem_c} item = *({elem_c} const *)at;\n        {prefix}_push(&list, item);\n    }}\n    return list;\n}}\n"));
                Ok(format!("{helper}({map})"))
            }
            "mapValues" => {
                let CType::Function(fid) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this Map.mapValues callback", span));
                };
                let ret = self.fn_type(fid).ret;
                let out_id = self.intern_map(key_ty, ret);
                let out_c = self.c_type_name(ret);
                let key_c = self.c_type_name(key_ty);
                let value_c = self.c_type_name(value_ty);
                let hash = self.hash_helper(key_ty)?;
                let eq = self.eq_helper(key_ty)?;
                let closure = self.closure_arg(&args[0], span)?;
                let out_ctor = format!(
                    "(mmap_{out_id} *)m_rt_map_new(sizeof({key_c}), sizeof({out_c}), {hash}, {eq})"
                );
                let helper = self.add_helper(format!("static mmap_{out_id} *@H@(const mmap_{id} *map, MClosure function) {{\n    {out_c} (*fn)(void *, {value_c}) = ({out_c} (*)(void *, {value_c}))function.invoke;\n    mmap_{out_id} *out = {out_ctor};\n    for (size_t i = 0; i < map->len; i++) {{\n        {key_c} k = *({key_c} const *)m_rt_map_key_at(map, i);\n        {value_c} v = *({value_c} const *)m_rt_map_value_at(map, i);\n        {out_c} mapped = fn(function.env, v);\n        m_rt_map_set(out, &k, &mapped);\n    }}\n    return out;\n}}\n"));
                Ok(format!("{helper}({map}, {closure})"))
            }
            "merge" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Map(id))?,
                    None => return Err(self.unsupported("Map.merge without a map", span)),
                };
                let ctor = self.map_ctor_helper(id)?;
                let key_c = self.c_type_name(key_ty);
                let value_c = self.c_type_name(value_ty);
                let temp = self.bind("map_merge", CType::Map(id));
                self.line(&format!("mmap_{id} *{temp} = {ctor}();"));
                for source in [map.as_str(), other.as_str()] {
                    self.line(&format!("for (size_t i = 0; i < (size_t)m_rt_map_len({source}); i++) {{ {key_c} k = *({key_c} const *)m_rt_map_key_at({source}, i); {value_c} v = *({value_c} const *)m_rt_map_value_at({source}, i); m_rt_map_set({temp}, &k, &v); }}"));
                }
                Ok(temp)
            }
            _ => Err(self.unsupported(&format!("the Map method `{name}`"), span)),
        }
    }

    fn range_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let range = self.expr(receiver)?;
        match name {
            "start" => Ok(format!("(({range}).start)")),
            "end" => Ok(format!("(({range}).end)")),
            "isInclusive" => Ok(format!("(({range}).inclusive)")),
            "len" => Ok(format!("(m_rt_range_len({range}))")),
            "contains" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("Range.contains without a value", span)),
                };
                Ok(format!("m_rt_range_contains({range}, {value})"))
            }
            "clone" => Ok(range),
            "toText" => Ok(format!("m_rt_range_to_text({range})")),
            _ => Err(self.unsupported(&format!("the Range method `{name}`"), span)),
        }
    }

    fn generic_call(
        &mut self,
        path: &[String],
        type_args: &[TypeExpr],
        args: &[Arg],
        expr: &Expr,
    ) -> Cg<String> {
        if path.len() == 1 {
            if let Some((decl, module)) = self.generic_functions.get(&path[0]).cloned() {
                return self.call_generic_function(&decl, module, type_args, args, expr.span);
            }
            if self.generic_structs.contains_key(&path[0]) {
                return self.call_generic_struct_constructor(&path[0], type_args, args, expr);
            }
        }
        if path.len() == 2 && path[0] == "Json" && path[1] == "decode" {
            if type_args.len() != 1 || args.len() != 1 {
                return Err(self.unsupported("`Json.decode` argument count", expr.span));
            }
            let ty = self.resolve_type(&type_args[0])?;
            let source = self.coerce_expr(&args[0].value, CType::Text)?;
            let Some(json_enum) = self.main_enums.get("JsonError").copied() else {
                return Err(self.unsupported("the `JsonError` type", expr.span));
            };
            let decoder = self.json_decode_helper(ty)?;
            let c_ty = self.c_type_name(ty);
            let id = self.result_type(ty, self.enum_ctype(json_enum));
            let helper = self.add_res_helper(id, "MStr *text", &format!("    bool ok = false;\n    MJson *json = m_rt_json_parse(text, &ok);\n    if (!ok) {{ const char *message = m_rt_json_last_error(); return m_res_{id}_err(m_rt_gen_json_error(m_text(message ? message : \"invalid JSON\"))); }}\n    {c_ty} value; memset(&value, 0, sizeof(value));\n    MStr *error = NULL;\n    if ({decoder}(json, &value, &error)) return m_res_{id}_ok(value);\n    return m_res_{id}_err(m_rt_gen_json_error(error ? error : m_text(\"JSON decode failed\")));"));
            return Ok(format!("{helper}({source})"));
        }
        if path.len() == 3
            && path[0] == "std"
            && path[1] == "data"
            && matches!(path[2].as_str(), "deserialize" | "fromJson")
        {
            let ty = match type_args.first() {
                Some(ty) => self.resolve_type(ty)?,
                None => {
                    return Err(self
                        .unsupported("`std.data.deserialize` without a type argument", expr.span))
                }
            };
            let source = match args.get(0) {
                Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                None => return Err(self.unsupported("`std.data.deserialize` argument", expr.span)),
            };
            let Some(json_enum) = self.main_enums.get("JsonError").copied() else {
                return Err(self.unsupported("the `JsonError` type", expr.span));
            };
            let decoder = self.json_decode_helper(ty)?;
            let c_ty = self.c_type_name(ty);
            let id = self.result_type(ty, self.enum_ctype(json_enum));
            let helper = self.add_res_helper(id, "MStr *text", &format!("    bool ok = false;\n    MJson *json = m_rt_json_parse(text, &ok);\n    if (!ok) {{ const char *message = m_rt_json_last_error(); return m_res_{id}_err(m_rt_gen_json_error(m_text(message ? message : \"invalid JSON\"))); }}\n    {c_ty} value; memset(&value, 0, sizeof(value));\n    MStr *error = NULL;\n    if ({decoder}(json, &value, &error)) return m_res_{id}_ok(value);\n    return m_res_{id}_err(m_rt_gen_json_error(error ? error : m_text(\"JSON decode failed\")));"));
            return Ok(format!("{helper}({source})"));
        }
        if path.len() == 3
            && path[0] == "std"
            && path[1] == "concurrent"
            && matches!(path[2].as_str(), "channel" | "mutex")
        {
            let inner = match type_args.first() {
                Some(ty) => self.resolve_type(ty)?,
                None => CType::Int,
            };
            if path[2] == "channel" {
                return Ok("m_rt_ext_channel_i64_new()".into());
            }
            let initial = match args.get(0) {
                Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                None => "0".to_string(),
            };
            let _ = inner;
            return Ok(format!("m_rt_ext_mutex_i64_new({initial})"));
        }
        if path.len() == 3 && path[0] == "std" {
            if let Some(code) = self.call_std_ext(&path[1], &path[2], args, expr.span)? {
                return Ok(code);
            }
        }
        if path.len() == 2
            && (path[1] == "new" || path[1] == "of")
            && matches!(
                path[0].as_str(),
                "List" | "Set" | "Queue" | "Stack" | "Deque" | "Iterator" | "Map"
            )
        {
            if path[0] == "Map" {
                let ty = match type_args.len() {
                    2 => CType::Map(self.intern_map(
                        self.resolve_type(&type_args[0])?,
                        self.resolve_type(&type_args[1])?,
                    )),
                    _ => self.ty(expr)?,
                };
                if let CType::Map(id) = ty {
                    let ctor = self.map_ctor_helper(id)?;
                    return Ok(format!("{ctor}()"));
                }
            }
            let elem = match type_args.first() {
                Some(arg) => self.resolve_type(arg)?,
                None => CType::Int,
            };
            if path[0] == "List" {
                let list_ty = self.intern_list(elem);
                let Some((element, prefix, _, _)) = self.list_info(list_ty) else {
                    return Err(self.unsupported("this `List` constructor", expr.span));
                };
                if path[1] == "new" {
                    return Ok(format!("{prefix}_empty()"));
                }
                let temp = self.bind("list", list_ty);
                self.line(&format!(
                    "{} {temp} = {prefix}_empty();",
                    self.c_type_name(list_ty)
                ));
                for arg in args {
                    let value = self.coerce_expr(&arg.value, element)?;
                    self.line(&format!("{prefix}_push(&{temp}, {value});"));
                }
                return Ok(temp);
            }
            let elem_id = self.intern_elem(elem);
            let ty = match path[0].as_str() {
                "Set" => CType::Set(elem_id),
                "Queue" => CType::Queue(elem_id),
                "Stack" => CType::Stack(elem_id),
                "Deque" => CType::Deque(elem_id),
                _ => CType::Iterator(elem_id),
            };
            if !args.is_empty() {
                return Err(
                    self.unsupported("this collection constructor with arguments", expr.span)
                );
            }
            let inner_c = self.c_type_name(elem);
            let _ = self.c_type_name(ty);
            let ctor = match ty {
                CType::Set(_) => {
                    let h = self.hash_helper(elem)?;
                    let e = self.eq_helper(elem)?;
                    format!("(mset_{elem_id} *)m_rt_set_new(sizeof({inner_c}), {h}, {e})")
                }
                CType::Queue(_) | CType::Stack(_) | CType::Deque(_) => {
                    format!("(mdeque_{elem_id} *)m_rt_deque_new(sizeof({inner_c}))")
                }
                _ => format!("(miter_{elem_id} *)m_rt_iter_new(sizeof({inner_c}))"),
            };
            return Ok(ctor);
        }
        Err(self.unsupported("generic calls in the native backend", expr.span))
    }

    fn json_encode_helper(&mut self, ty: CType) -> Cg<String> {
        let key = self.c_type_name(ty);
        if let Some(helper) = self.json_encoders.get(&key) {
            return Ok(helper.clone());
        }
        let c_ty = self.c_type_name(ty);
        let body = match ty {
            CType::Json => "    return value;".to_string(),
            CType::Int => "    return m_rt_json_int(value);".to_string(),
            CType::Float => "    return m_rt_json_float(value);".to_string(),
            CType::Bool => "    return m_rt_json_bool(value);".to_string(),
            CType::Text => "    return m_rt_json_text(value);".to_string(),
            CType::Option(id) => {
                let inner = self.option_types.borrow()[id];
                let encoder = self.json_encode_helper(inner)?;
                format!("    if (!value.present || !value.value) return NULL;\n    return {encoder}(*value.value);")
            }
            _ if self.list_info(ty).is_some() => {
                let (element, _, list_c, _) = self.list_info(ty).unwrap();
                let encoder = self.json_encode_helper(element)?;
                format!("    MJson **items = NULL;\n    size_t count = 0;\n    if (value.len) items = (MJson **)malloc(value.len * sizeof(MJson *));\n    if (value.len && !items) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n    for (size_t i = 0; i < value.len; i++) {{\n        MJson *encoded = {encoder}(value.items[i]);\n        if (!encoded) encoded = m_rt_json_null();\n        items[count++] = encoded;\n    }}\n    MJson *out = m_rt_json_array(count, items);\n    free(items);\n    (void)sizeof({list_c});\n    return out;")
            }
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let mut lines = String::new();
                lines.push_str(&format!("    size_t count = 0;\n    MStr **keys = (MStr **)calloc({}, sizeof(MStr *));\n    MJson **values = (MJson **)calloc({}, sizeof(MJson *));\n    if (!keys || !values) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n", fields.len().max(1), fields.len().max(1)));
                for (name, field_ty) in &fields {
                    let encoder = self.json_encode_helper(*field_ty)?;
                    let field_name = c_field_name(name);
                    if matches!(field_ty, CType::Option(_)) {
                        lines.push_str(&format!("    {{\n        MJson *field = {encoder}(value.{field_name});\n        if (field) {{ keys[count] = m_text(\"{name}\"); values[count] = field; count++; }}\n    }}\n"));
                    } else {
                        lines.push_str(&format!("    {{\n        MJson *field = {encoder}(value.{field_name});\n        keys[count] = m_text(\"{name}\"); values[count] = field ? field : m_rt_json_null(); count++;\n    }}\n"));
                    }
                }
                lines.push_str("    MJson *out = m_rt_json_object(count, keys, values);\n    free(keys);\n    free(values);\n    return out;");
                lines
            }
            _ => return Err(self.unsupported("`Json.encode` for this value type", Span::new(0, 0))),
        };
        let source = format!("static MJson *@H@({c_ty} value) {{\n{body}\n}}\n");
        let helper = self.add_helper(source);
        self.json_encoders.insert(key, helper.clone());
        Ok(helper)
    }

    fn json_decode_helper(&mut self, ty: CType) -> Cg<String> {
        let key = self.c_type_name(ty);
        if let Some(helper) = self.json_decoders.get(&key) {
            return Ok(helper.clone());
        }
        let c_ty = self.c_type_name(ty);
        let mut body = String::new();
        match ty {
            CType::Int => body.push_str("    if (!json || !m_rt_json_get_int_value(json, out)) { *error = m_text(\"expected an integer\"); return false; }\n    return true;"),
            CType::Float => body.push_str("    if (!json || !m_rt_json_get_float_value(json, out)) { *error = m_text(\"expected a number\"); return false; }\n    return true;"),
            CType::Number => body.push_str("    if (!json || json->kind != M_JSON_NUMBER) { *error = m_text(\"expected a number\"); return false; }\n    int64_t integer = 0;\n    if (m_rt_json_get_int_value(json, &integer)) { *out = m_num_int(integer); return true; }\n    double floating = 0;\n    if (m_rt_json_get_float_value(json, &floating)) { *out = m_num_float(floating); return true; }\n    *error = m_text(\"expected a number\"); return false;"),
            CType::Bool => body.push_str("    if (!json || !m_rt_json_get_bool_value(json, out)) { *error = m_text(\"expected a boolean\"); return false; }\n    return true;"),
            CType::Text => body.push_str("    if (!json || !m_rt_json_get_text_value(json, out)) { *error = m_text(\"expected a text\"); return false; }\n    return true;"),
            CType::Json => body.push_str("    if (!json) { *error = m_text(\"expected a JSON value\"); return false; }\n    *out = json;\n    return true;"),
            CType::Option(id) => {
                let inner = self.option_types.borrow()[id];
                let inner_c = self.c_type_name(inner);
                let decoder = self.json_decode_helper(inner)?;
                body.push_str(&format!("    if (json == NULL || m_rt_json_is_null(json)) {{ *out = m_opt_{id}_none(); return true; }}\n    {inner_c} decoded; memset(&decoded, 0, sizeof(decoded));\n    if (!{decoder}(json, &decoded, error)) return false;\n    *out = m_opt_{id}_some(decoded);\n    return true;"));
            }
            _ if self.list_info(ty).is_some() => {
                let (element, prefix, _, _) = self.list_info(ty).unwrap();
                let element_c = self.c_type_name(element);
                let decoder = self.json_decode_helper(element)?;
                body.push_str(&format!("    if (!json || json->kind != M_JSON_ARRAY) {{ *error = m_text(\"expected a JSON array\"); return false; }}\n    {c_ty} list = {prefix}_empty();\n    for (size_t i = 0; i < json->array.len; i++) {{\n        {element_c} item; memset(&item, 0, sizeof(item));\n        if (!{decoder}(json->array.items[i], &item, error)) return false;\n        {prefix}_push(&list, item);\n    }}\n    *out = list;\n    return true;"));
            }
            CType::Struct(index) => {
                let fields = self.structs[index].fields.clone();
                let defaults = self.structs[index].defaults.clone();
                body.push_str("    if (!json || json->kind != M_JSON_OBJECT) { *error = m_text(\"expected a JSON object\"); return false; }\n    memset(out, 0, sizeof(*out));\n");
                for (name, field_ty) in &fields {
                    let decoder = self.json_decode_helper(*field_ty)?;
                    let field_c = c_field_name(name);
                    let field_ty_c = self.c_type_name(*field_ty);
                    let name_lit = c_string_literal(name);
                    let is_option = matches!(field_ty, CType::Option(_));
                    let default_value = if is_option {
                        let id = match field_ty { CType::Option(id) => *id, _ => 0 };
                        Some(format!("m_opt_{id}_none()"))
                    } else if defaults.contains_key(name) || matches!(field_ty, CType::List(_) | CType::StructList(_) | CType::TextList | CType::IntList) {
                        Some(self.default_code(*field_ty)?)
                    } else {
                        None
                    };
                    if let Some(value) = default_value {
                        body.push_str(&format!("    {{\n        MJson *field = m_rt_json_get_key(json, m_text({name_lit}));\n        if (field == NULL) {{ out->{field_c} = {value}; }}\n        else {{\n            {field_ty_c} decoded; memset(&decoded, 0, sizeof(decoded));\n            if (!{decoder}(field, &decoded, error)) return false;\n            out->{field_c} = decoded;\n        }}\n    }}\n"));
                    } else {
                        body.push_str(&format!("    {{\n        MJson *field = m_rt_json_get_key(json, m_text({name_lit}));\n        if (field == NULL) {{ *error = m_concat(m_text(\"missing required field \"), m_text({name_lit})); return false; }}\n        {field_ty_c} decoded; memset(&decoded, 0, sizeof(decoded));\n        if (!{decoder}(field, &decoded, error)) return false;\n        out->{field_c} = decoded;\n    }}\n"));
                    }
                }
                body.push_str("    return true;");
            }
            _ => return Err(self.unsupported("`Json.decode` for this type", Span::new(0, 0))),
        }
        let source =
            format!("static bool @H@(MJson *json, {c_ty} *out, MStr **error) {{\n{body}\n}}\n");
        let helper = self.add_helper(source);
        self.json_decoders.insert(key, helper.clone());
        Ok(helper)
    }

    fn json_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let json = self.expr(receiver)?;
        let key_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("Json.{name} argument {index}"), span)),
            }
        };
        match name {
            "len" => Ok(format!("m_rt_json_len({json})")),
            "has" => {
                let key = key_arg(self, 0)?;
                Ok(format!("m_rt_json_has({json}, {key})"))
            }
            "asText" => {
                let opt = self.option_type(CType::Text);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json) {{\n    MStr *out = NULL;\n    if (m_rt_json_get_text_value(json, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({json})"))
            }
            "asInt" => {
                let opt = self.option_type(CType::Int);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json) {{\n    int64_t out = 0;\n    if (m_rt_json_get_int_value(json, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({json})"))
            }
            "asFloat" => {
                let opt = self.option_type(CType::Float);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json) {{\n    double out = 0;\n    if (m_rt_json_get_float_value(json, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({json})"))
            }
            "asBool" => {
                let opt = self.option_type(CType::Bool);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json) {{\n    bool out = false;\n    if (m_rt_json_get_bool_value(json, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}({json})"))
            }
            "asArray" | "asList" | "array" => {
                let list_ty = self.intern_list(CType::Json);
                let CType::List(list_id) = list_ty else {
                    return Err(self.unsupported("Json array type", span));
                };
                let opt = self.option_type(list_ty);
                let prefix = format!("m_list_{list_id}");
                let list_c = format!("mlist_{list_id}");
                let key_opt = args.get(0).map(|_| key_arg(self, 0)).transpose()?;
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json{param}) {{\n    MJson *field = json{field};\n    if (!field || field->kind != M_JSON_ARRAY) return m_opt_{opt}_none();\n    {list_c} list = {prefix}_empty();\n    for (size_t i = 0; i < field->array.len; i++) {prefix}_push(&list, field->array.items[i]);\n    return m_opt_{opt}_some(list);\n}}\n", param = if key_opt.is_some() { ", MStr *key" } else { "" }, field = if key_opt.is_some() { " = m_rt_json_get_key(json, key)" } else { "" }));
                if let Some(key) = key_opt {
                    Ok(format!("{helper}({json}, {key})"))
                } else {
                    Ok(format!("{helper}({json})"))
                }
            }
            "text" | "int" | "float" | "bool" => {
                let key = key_arg(self, 0)?;
                let opt_ty = match name {
                    "text" => CType::Text,
                    "int" => CType::Int,
                    "float" => CType::Float,
                    _ => CType::Bool,
                };
                let opt = self.option_type(opt_ty);
                let c = self.c_type_name(opt_ty);
                let getter = match name {
                    "text" => "m_rt_json_get_text_value",
                    "int" => "m_rt_json_get_int_value",
                    "float" => "m_rt_json_get_float_value",
                    _ => "m_rt_json_get_bool_value",
                };
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json, MStr *key) {{\n    MJson *field = m_rt_json_get_key(json, key);\n    if (!field) return m_opt_{opt}_none();\n    {c} out; memset(&out, 0, sizeof(out));\n    if (!{getter}(field, &out)) return m_opt_{opt}_none();\n    return m_opt_{opt}_some(out);\n}}\n"));
                Ok(format!("{helper}({json}, {key})"))
            }
            "at" | "require" => {
                let pointer = key_arg(self, 0)?;
                if name == "at" {
                    let opt = self.option_type(CType::Json);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json, MStr *pointer) {{\n    MJson *found = m_rt_json_at(json, pointer);\n    if (!found) return m_opt_{opt}_none();\n    return m_opt_{opt}_some(found);\n}}\n"));
                    Ok(format!("{helper}({json}, {pointer})"))
                } else {
                    let Some(json_enum) = self.main_enums.get("JsonError").copied() else {
                        return Err(self.unsupported("the `JsonError` type", span));
                    };
                    let id = self.result_type(CType::Json, self.enum_ctype(json_enum));
                    let helper = self.add_res_helper(id, "MJson *json, MStr *pointer", &format!("    MJson *found = m_rt_json_at(json, pointer);\n    if (found) return m_res_{id}_ok(found);\n    return m_res_{id}_err(m_rt_gen_json_error(m_concat(m_text(\"missing JSON path: \"), pointer)));"));
                    Ok(format!("{helper}({json}, {pointer})"))
                }
            }
            "get" => {
                let key = key_arg(self, 0)?;
                let opt = self.option_type(CType::Json);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json, MStr *key) {{\n    MJson *field = m_rt_json_get_key(json, key);\n    if (!field) return m_opt_{opt}_none();\n    return m_opt_{opt}_some(field);\n}}\n"));
                Ok(format!("{helper}({json}, {key})"))
            }
            "object" => {
                let opt = self.option_type(CType::Json);
                let key_opt = args.get(0).map(|_| key_arg(self, 0)).transpose()?;
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *json{param}) {{\n    MJson *field = json{field};\n    if (!field || field->kind != M_JSON_OBJECT) return m_opt_{opt}_none();\n    return m_opt_{opt}_some(field);\n}}\n", param = if key_opt.is_some() { ", MStr *key" } else { "" }, field = if key_opt.is_some() { " = m_rt_json_get_key(json, key)" } else { "" }));
                if let Some(key) = key_opt {
                    Ok(format!("{helper}({json}, {key})"))
                } else {
                    Ok(format!("{helper}({json})"))
                }
            }
            "clone" | "toText" => Ok(json),
            _ => Err(self.unsupported(&format!("the Json method `{name}`"), span)),
        }
    }

    fn text_builder_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let builder = self.expr(receiver)?;
        match name {
            "append" | "appendLine" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("TextBuilder.append without text", span)),
                };
                let func = if name == "append" {
                    "m_rt_tb_append"
                } else {
                    "m_rt_tb_append_line"
                };
                Ok(format!("{func}({builder}, {text})"))
            }
            "appendChar" => {
                let cp = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => {
                        return Err(
                            self.unsupported("TextBuilder.appendChar without a character", span)
                        )
                    }
                };
                Ok(format!("m_rt_tb_append_char({builder}, {cp})"))
            }
            "appendInt" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => {
                        return Err(self.unsupported("TextBuilder.appendInt without a value", span))
                    }
                };
                Ok(format!("m_rt_tb_append_int({builder}, {value})"))
            }
            "appendFloat" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Float)?,
                    None => {
                        return Err(
                            self.unsupported("TextBuilder.appendFloat without a value", span)
                        )
                    }
                };
                Ok(format!("m_rt_tb_append_float({builder}, {value})"))
            }
            "appendBool" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Bool)?,
                    None => {
                        return Err(self.unsupported("TextBuilder.appendBool without a value", span))
                    }
                };
                Ok(format!("m_rt_tb_append_bool({builder}, {value})"))
            }
            "clear" => Ok(format!("m_rt_tb_clear({builder})")),
            "len" => Ok(format!("m_rt_tb_len({builder})")),
            "isEmpty" => Ok(format!("m_rt_tb_is_empty({builder})")),
            "build" | "format" => Ok(format!("m_rt_tb_build({builder})")),
            _ => Err(self.unsupported(&format!("the TextBuilder method `{name}`"), span)),
        }
    }

    fn regex_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let regex = self.expr(receiver)?;
        match name {
            "pattern" => Ok(format!("m_rt_regex_pattern_text({regex})")),
            "groupCount" => Ok(format!("((int64_t)({regex})->group_count)")),
            "isMatch" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.isMatch without text", span)),
                };
                Ok(format!("m_rt_regex_is_match({regex}, {text})"))
            }
            "find" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.find without text", span)),
                };
                let opt = self.option_type(CType::Text);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MRx *regex, MStr *text) {{\n    MRxMatch match; memset(&match, 0, sizeof(match));\n    if (!m_rt_regex_find_from(regex, text, 0, &match)) return m_opt_{opt}_none();\n    MStr *out = m_text_n(match.text->data, match.text->len);\n    m_rt_regex_match_free(&match);\n    return m_opt_{opt}_some(out);\n}}\n"));
                Ok(format!("{helper}({regex}, {text})"))
            }
            "findIndex" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.findIndex without text", span)),
                };
                let opt = self.option_type(CType::Int);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MRx *regex, MStr *text) {{\n    MRxMatch match; memset(&match, 0, sizeof(match));\n    if (!m_rt_regex_find_from(regex, text, 0, &match)) return m_opt_{opt}_none();\n    int64_t index = (int64_t)match.start;\n    m_rt_regex_match_free(&match);\n    return m_opt_{opt}_some(index);\n}}\n"));
                Ok(format!("{helper}({regex}, {text})"))
            }
            "findAll" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.findAll without text", span)),
                };
                Ok(format!("m_rt_regex_find_all_texts({regex}, {text})"))
            }
            "replace" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.replace without text", span)),
                };
                let replacement = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => {
                        return Err(self.unsupported("Regex.replace without a replacement", span))
                    }
                };
                Ok(format!(
                    "m_rt_regex_replace_all({regex}, {text}, {replacement})"
                ))
            }
            "split" => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Regex.split without text", span)),
                };
                Ok(format!("m_rt_regex_split({regex}, {text})"))
            }
            _ => Err(self.unsupported(&format!("the Regex method `{name}`"), span)),
        }
    }

    fn text_method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let recv = self.expr(receiver)?;
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("Text.{name} argument {index}"), span)),
            }
        };
        match name {
            "clone" => {
                if !args.is_empty() {
                    return Err(self.unsupported("Text.clone with arguments", span));
                }
                Ok(recv)
            }
            "len" => Ok(format!("m_text_char_len({recv})")),
            "isEmpty" => Ok(format!("(({recv})->len == 0)")),
            "trim" => Ok(format!("m_text_trim({recv})")),
            "toLower" => Ok(format!("m_text_lower({recv})")),
            "toUpper" => Ok(format!("m_text_upper({recv})")),
            "contains" | "startsWith" | "endsWith" => {
                let needle = text_arg(self, 0)?;
                let function = match name {
                    "contains" => "m_text_contains",
                    "startsWith" => "m_text_starts_with",
                    _ => "m_text_ends_with",
                };
                Ok(format!("{function}({recv}, {needle})"))
            }
            "split" => {
                let separator = text_arg(self, 0)?;
                Ok(format!("m_text_split({recv}, {separator})"))
            }
            "splitWhitespace" => Ok(format!("m_text_split_whitespace({recv})")),
            "lines" => Ok(format!("m_text_lines({recv})")),
            "bytes" => Ok(format!("m_text_bytes({recv})")),
            "replace" => {
                let from = text_arg(self, 0)?;
                let to = text_arg(self, 1)?;
                Ok(format!("m_text_replace({recv}, {from}, {to})"))
            }
            "indexOf" | "lastIndexOf" => {
                let needle = text_arg(self, 0)?;
                let id = self.option_type(CType::Int);
                let call = if name == "indexOf" {
                    "m_text_index_of(text, needle)"
                } else {
                    "m_text_last_index_of(text, needle)"
                };
                let source = format!(
                    "static mopt_{id} @H@(MStr *text, MStr *needle) {{\n    int64_t index = {call};\n    if (index < 0) return m_opt_{id}_none();\n    return m_opt_{id}_some(index);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {needle})"))
            }
            "charAt" | "codePointAt" => {
                let index = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => {
                        return Err(self.unsupported(&format!("Text.{name} without an index"), span))
                    }
                };
                if name == "charAt" {
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MStr *text, int64_t index) {{\n    bool present = false;\n    MStr *out = m_rt_text_char_at(text, index, &present);\n    if (present) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv}, {index})"))
                } else {
                    let opt = self.option_type(CType::Int);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MStr *text, int64_t index) {{\n    bool present = false;\n    int64_t out = m_rt_text_code_point_at(text, index, &present);\n    if (present) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv}, {index})"))
                }
            }
            "chars" => Ok(format!("m_rt_text_chars({recv})")),
            "iter" | "iterate" => {
                let id = self.intern_elem(CType::Int);
                let helper = self.add_helper(format!("static miter_{id} *@H@(MStr *text) {{\n    miter_{id} *it = (miter_{id} *)m_rt_iter_new(sizeof(int64_t));\n    size_t pos = 0;\n    while (pos < text->len) {{\n        uint32_t cp = 0;\n        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);\n        if (step == 0) step = 1;\n        int64_t item = (int64_t)cp;\n        m_rt_iter_push(it, &item);\n        pos += (size_t)step;\n    }}\n    return it;\n}}\n"));
                Ok(format!("{helper}({recv})"))
            }
            "byteLen" => Ok(format!("m_rt_text_byte_len({recv})")),
            "trimStart" => Ok(format!("m_rt_text_trim_start({recv})")),
            "trimEnd" => Ok(format!("m_rt_text_trim_end({recv})")),
            "reverse" => Ok(format!("m_rt_text_reverse({recv})")),
            "repeat" => {
                let count = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("Text.repeat without a count", span)),
                };
                Ok(format!("m_rt_text_repeat({recv}, {count})"))
            }
            "padStart" | "padEnd" => {
                let width = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("Text.pad without a width", span)),
                };
                let fill = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("Text.pad without fill", span)),
                };
                let start = if name == "padStart" { "true" } else { "false" };
                Ok(format!("m_rt_text_pad({recv}, {width}, {fill}, {start})"))
            }
            "slice" => {
                if args.len() != 2 {
                    return Err(self.unsupported("Text.slice without two indexes", span));
                }
                let start = self.coerce_expr(&args[0].value, CType::Int)?;
                let end = self.coerce_expr(&args[1].value, CType::Int)?;
                let id = self.option_type(CType::Text);
                let source = format!(
                    "static mopt_{id} @H@(MStr *text, int64_t start, int64_t end) {{\n    MStr *out = NULL;\n    if (m_text_slice_chars(text, start, end, &out)) return m_opt_{id}_some(out);\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {start}, {end})"))
            }
            _ => Err(self.unsupported(&format!("the Text method `{name}`"), span)),
        }
    }

    fn option_method_call(
        &mut self,
        receiver: &Expr,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let inner = self.option_types.borrow()[id];
        let inner_c = self.c_type_name(inner);
        match name {
            "isSome" => Ok(format!("(({}) .present)", self.expr(receiver)?)),
            "isNone" => Ok(format!("(!({}).present)", self.expr(receiver)?)),
            "unwrap" => Ok(format!("m_opt_{id}_unwrap({})", self.expr(receiver)?)),
            "unwrapOr" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.unwrapOr without one argument", span));
                }
                let recv = self.expr(receiver)?;
                let fallback = self.coerce_expr(&args[0].value, inner)?;
                Ok(format!("m_opt_{id}_or({recv}, {fallback})"))
            }
            "unwrapOrElse" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.unwrapOrElse without one argument", span));
                }
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {inner_c} @H@(mopt_{id} option, MClosure function) {{\n    if (option.present && option.value) return *option.value;\n    {inner_c} (*fn)(void *) = ({inner_c} (*)(void *))function.invoke;\n    return fn(function.env);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "map" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.map without one argument", span));
                }
                let CType::Function(fn_id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this Option.map callback", span));
                };
                let ret = self.fn_type(fn_id).ret;
                let ret_c = self.c_type_name(ret);
                let out_id = self.option_type(ret);
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static mopt_{out_id} @H@(mopt_{id} option, MClosure function) {{\n    if (!option.present || !option.value) return m_opt_{out_id}_none();\n    {ret_c} (*fn)(void *, {inner_c}) = ({ret_c} (*)(void *, {inner_c}))function.invoke;\n    return m_opt_{out_id}_some(fn(function.env, *option.value));\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "filter" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.filter without one argument", span));
                }
                let recv = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static mopt_{id} @H@(mopt_{id} option, MClosure function) {{\n    if (!option.present || !option.value) return option;\n    bool (*fn)(void *, {inner_c}) = (bool (*)(void *, {inner_c}))function.invoke;\n    if (fn(function.env, *option.value)) return option;\n    return m_opt_{id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "andThen" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.andThen without one argument", span));
                }
                let fn_id = match self.ty(&args[0].value) {
                    Ok(CType::Function(fn_id))
                        if matches!(self.fn_type(fn_id).ret, CType::Option(_)) =>
                    {
                        fn_id
                    }
                    _ => self.intern_fn_type(vec![inner], CType::Option(id)),
                };
                let ret = self.fn_type(fn_id).ret;
                let out_id = match ret {
                    CType::Option(out_id) => out_id,
                    _ => id,
                };
                let recv = self.expr(receiver)?;
                let closure = if let ExprKind::Closure { params, body, .. } = &args[0].value.kind {
                    let (name, env) = self.register_closure(fn_id, params, body)?;
                    format!("(MClosure){{ .invoke = (void (*)(void)){name}, .env = {env} }}")
                } else {
                    self.closure_arg(&args[0], span)?
                };
                let source = format!(
                    "static mopt_{out_id} @H@(mopt_{id} option, MClosure function) {{\n    if (!option.present || !option.value) return m_opt_{out_id}_none();\n    mopt_{out_id} (*fn)(void *, {inner_c}) = (mopt_{out_id} (*)(void *, {inner_c}))function.invoke;\n    return fn(function.env, *option.value);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {closure})"))
            }
            "orElse" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.orElse without one argument", span));
                }
                let recv = self.expr(receiver)?;
                let other = self.coerce_expr(&args[0].value, CType::Option(id))?;
                let source = format!(
                    "static mopt_{id} @H@(mopt_{id} first, mopt_{id} second) {{\n    if (first.present && first.value) return first;\n    return second;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {other})"))
            }
            "contains" => {
                if args.len() != 1 {
                    return Err(self.unsupported("Option.contains without one argument", span));
                }
                let recv = self.expr(receiver)?;
                let needle = self.coerce_expr(&args[0].value, inner)?;
                let eq = self.eq_code(inner, "*option.value", "needle");
                let source = format!(
                    "static bool @H@(mopt_{id} option, {inner_c} needle) {{\n    return option.present && option.value && ({eq});\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({recv}, {needle})"))
            }
            _ => Err(self.unsupported(&format!("the Option method `{name}`"), span)),
        }
    }

    fn result_method_call(
        &mut self,
        receiver: &Expr,
        id: usize,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let (ok_ty, err_ty) = self.result_types.borrow()[id];
        let ok_c = if ok_ty == CType::Unit {
            "char".to_string()
        } else {
            self.c_type_name(ok_ty)
        };
        let err_c = if err_ty == CType::Unit {
            "char".to_string()
        } else {
            self.c_type_name(err_ty)
        };
        let check = |count: usize| -> Cg<()> {
            if args.len() != count {
                return Err(self.unsupported(
                    &format!("Result.{name} with {} argument(s)", args.len()),
                    span,
                ));
            }
            Ok(())
        };
        match name {
            "isOk" => {
                check(0)?;
                Ok(format!("(({}).ok)", self.expr(receiver)?))
            }
            "isErr" => {
                check(0)?;
                Ok(format!("(!({}).ok)", self.expr(receiver)?))
            }
            "unwrap" => {
                check(0)?;
                let value = self.expr(receiver)?;
                let message = if self.format_supported(err_ty) {
                    let err_fmt = self
                        .format_expr(err_ty, "r.err_value")
                        .unwrap_or_else(|| "m_text(\"\")".into());
                    format!(
                        "m_concat(m_text(\"unwrap of Err(\"), m_concat({err_fmt}, m_text(\")\")))"
                    )
                } else {
                    "m_text(\"unwrap of Err\")".to_string()
                };
                let source = format!(
                    "static {ok_c} @H@(mres_{id} r) {{\n    if (!r.ok) m_panic({message});\n    return r.ok_value;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value})"))
            }
            "unwrapOr" => {
                check(1)?;
                let value = self.expr(receiver)?;
                let fallback = self.coerce_expr(&args[0].value, ok_ty)?;
                let source = format!(
                    "static {ok_c} @H@(mres_{id} r, {ok_c} fallback) {{\n    return r.ok ? r.ok_value : fallback;\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value}, {fallback})"))
            }
            "unwrapOrElse" => {
                check(1)?;
                let value = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static {ok_c} @H@(mres_{id} r, MClosure function) {{\n    if (r.ok) return r.ok_value;\n    {ok_c} (*fn)(void *, {err_c}) = ({ok_c} (*)(void *, {err_c}))function.invoke;\n    return fn(function.env, r.err_value);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value}, {closure})"))
            }
            "ok" => {
                check(0)?;
                let value = self.expr(receiver)?;
                let opt_id = self.option_type(ok_ty);
                let source = format!(
                    "static mopt_{opt_id} @H@(mres_{id} r) {{\n    if (r.ok) return m_opt_{opt_id}_some(r.ok_value);\n    return m_opt_{opt_id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value})"))
            }
            "err" => {
                check(0)?;
                let value = self.expr(receiver)?;
                let opt_id = self.option_type(err_ty);
                let source = format!(
                    "static mopt_{opt_id} @H@(mres_{id} r) {{\n    if (!r.ok) return m_opt_{opt_id}_some(r.err_value);\n    return m_opt_{opt_id}_none();\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value})"))
            }
            "map" => {
                check(1)?;
                let CType::Function(fn_id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this Result.map callback", span));
                };
                let ret = self.fn_type(fn_id).ret;
                let ret_c = self.c_type_name(ret);
                let out_id = self.result_type(ret, err_ty);
                let value = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static mres_{out_id} @H@(mres_{id} r, MClosure function) {{\n    if (!r.ok) return m_res_{out_id}_err(r.err_value);\n    {ret_c} (*fn)(void *, {ok_c}) = ({ret_c} (*)(void *, {ok_c}))function.invoke;\n    return m_res_{out_id}_ok(fn(function.env, r.ok_value));\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value}, {closure})"))
            }
            "mapErr" => {
                check(1)?;
                let CType::Function(fn_id) = self.ty(&args[0].value)? else {
                    return Err(self.unsupported("this Result.mapErr callback", span));
                };
                let ret = self.fn_type(fn_id).ret;
                let ret_c = self.c_type_name(ret);
                let out_id = self.result_type(ok_ty, ret);
                let value = self.expr(receiver)?;
                let closure = self.closure_arg(&args[0], span)?;
                let source = format!(
                    "static mres_{out_id} @H@(mres_{id} r, MClosure function) {{\n    if (r.ok) return m_res_{out_id}_ok(r.ok_value);\n    {ret_c} (*fn)(void *, {err_c}) = ({ret_c} (*)(void *, {err_c}))function.invoke;\n    return m_res_{out_id}_err(fn(function.env, r.err_value));\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value}, {closure})"))
            }
            "andThen" => {
                check(1)?;
                let fn_id = match self.ty(&args[0].value) {
                    Ok(CType::Function(fn_id))
                        if matches!(self.fn_type(fn_id).ret, CType::Result(..)) =>
                    {
                        fn_id
                    }
                    _ => self.intern_fn_type(vec![ok_ty], CType::Result(id)),
                };
                let ret = self.fn_type(fn_id).ret;
                let CType::Result(out_id) = ret else {
                    return Err(self.unsupported("this Result.andThen result type", span));
                };
                let value = self.expr(receiver)?;
                let closure = if let ExprKind::Closure { params, body, .. } = &args[0].value.kind {
                    let (name, env) = self.register_closure(fn_id, params, body)?;
                    format!("(MClosure){{ .invoke = (void (*)(void)){name}, .env = {env} }}")
                } else {
                    self.closure_arg(&args[0], span)?
                };
                let source = format!(
                    "static mres_{out_id} @H@(mres_{id} r, MClosure function) {{\n    if (!r.ok) return m_res_{out_id}_err(r.err_value);\n    mres_{out_id} (*fn)(void *, {ok_c}) = (mres_{out_id} (*)(void *, {ok_c}))function.invoke;\n    return fn(function.env, r.ok_value);\n}}\n"
                );
                let helper = self.add_helper(source);
                Ok(format!("{helper}({value}, {closure})"))
            }
            _ => Err(self.unsupported(&format!("the Result method `{name}`"), span)),
        }
    }

    fn format_fn(&self, ty: CType) -> Option<String> {
        match ty {
            CType::Text | CType::Int | CType::Float | CType::Bool | CType::Number => None,
            CType::Struct(index) => Some(format!("m_fmt_struct_{}", self.structs[index].c_name)),
            CType::Enum(index) => Some(format!("m_fmt_enum_{}", self.enums[index].c_name)),
            CType::PayloadEnum(index) => Some(format!("m_fmt_penum_{}", self.enums[index].c_name)),
            CType::Option(id) => Some(format!("m_fmt_opt_{id}")),
            CType::Result(id) => Some(format!("m_fmt_res_{id}")),
            CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_) => self
                .list_info(ty)
                .map(|(_, prefix, _, _)| format!("m_fmt_{prefix}")),
            CType::Unit
            | CType::Function(_)
            | CType::Pointer
            | CType::Duration
            | CType::DateTime
            | CType::Json
            | CType::TextBuilder => None,
            CType::Map(_) => Some(format!(
                "m_fmt_map_{}",
                match ty {
                    CType::Map(i) => i,
                    _ => 0,
                }
            )),
            CType::Set(_) => Some(format!(
                "m_fmt_set_{}",
                match ty {
                    CType::Set(i) => i,
                    _ => 0,
                }
            )),
            CType::Queue(_) => Some(format!(
                "m_fmt_queue_{}",
                match ty {
                    CType::Queue(i) => i,
                    _ => 0,
                }
            )),
            CType::Stack(_) => Some(format!(
                "m_fmt_stack_{}",
                match ty {
                    CType::Stack(i) => i,
                    _ => 0,
                }
            )),
            CType::Deque(_) => Some(format!(
                "m_fmt_deque_{}",
                match ty {
                    CType::Deque(i) => i,
                    _ => 0,
                }
            )),
            CType::Capability(_)
            | CType::Regex
            | CType::File
            | CType::ArgParser
            | CType::ParsedArgs
            | CType::Range
            | CType::Iterator(_)
            | CType::Ext(_) => None,
        }
    }

    fn format_expr(&self, ty: CType, code: &str) -> Option<String> {
        match ty {
            CType::Text => Some(code.to_string()),
            CType::Int => Some(format!("m_text_of_int({code})")),
            CType::Float => Some(format!("m_text_of_float({code})")),
            CType::Bool => Some(format!("m_text_of_bool({code})")),
            CType::Number => Some(format!("m_text_of_num({code})")),
            CType::Duration => Some(format!("m_rt_dur_to_text({code})")),
            CType::DateTime => Some(format!("m_rt_datetime_format_iso({code})")),
            CType::Json => Some(format!("m_rt_json_stringify({code})")),
            CType::TextBuilder => Some(format!("m_rt_tb_build({code})")),
            CType::Range => Some(format!("m_rt_range_to_text({code})")),
            _ => self
                .format_fn(ty)
                .map(|function| format!("{function}({code})")),
        }
    }

    fn emit_text(&mut self, parts: &[TextPart]) -> Cg<String> {
        let mut code = "m_text(\"\")".to_string();
        for part in parts {
            let piece = match part {
                TextPart::Literal(text) => {
                    // `m_text` uses strlen, which would cut a NUL byte. The
                    // interpreter prints the exact bytes, so pass the length.
                    format!("m_text_n({}, {})", c_string(text), text.as_bytes().len())
                }
                TextPart::Expr { expr, spec } => {
                    let value = self.expr(expr)?;
                    let value_ty = self.ty(expr)?;
                    let formatted = self.format_expr(value_ty, &value);
                    let Some(mut piece) = formatted else {
                        return Err(self.unsupported("interpolating this value", expr.span));
                    };
                    if let Some(spec) = spec {
                        let clean = spec.strip_prefix(':').unwrap_or(spec);
                        if value_ty == CType::Float {
                            if let Some(precision) = clean
                                .strip_prefix('.')
                                .and_then(|digits| digits.parse::<usize>().ok())
                            {
                                piece = format!("m_text_of_float_prec({value}, {precision})");
                            }
                        }
                        piece = self.apply_format(&piece, expr, spec);
                    }
                    piece
                }
            };
            code = format!("m_concat({code}, {piece})");
        }
        Ok(code)
    }

    fn apply_format(&self, text: &str, expr: &Expr, spec: &str) -> String {
        let spec = spec.strip_prefix(':').unwrap_or(spec);
        if spec.is_empty() {
            return text.to_string();
        }
        let ty = self.ty(expr).ok();
        match (spec, ty) {
            ("?", Some(CType::Text)) => format!("m_text_quote({text})"),
            ("x", Some(CType::Int)) => format!("m_text_hex({text}, 0)"),
            ("X", Some(CType::Int)) => format!("m_text_hex({text}, 1)"),
            ("b", Some(CType::Int)) => format!("m_text_bin({text})"),
            ("o", Some(CType::Int)) => format!("m_text_oct({text})"),
            ("d", Some(CType::Int)) => text.to_string(),
            _ => {
                let width = spec
                    .trim_end_matches(|c: char| c.is_ascii_alphabetic())
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .parse::<usize>()
                    .unwrap_or(0);
                if width > 0 {
                    format!("m_text_pad_left({text}, {width})")
                } else {
                    text.to_string()
                }
            }
        }
    }

    fn path_expr(&mut self, path: &[String], span: Span) -> Cg<String> {
        if path.len() == 1 {
            let name = &path[0];
            if let Some(local) = self.lookup(name) {
                return Ok(local.c_name.clone());
            }
            if let Some(global) = self.globals.get(name) {
                return Ok(global.c_name.clone());
            }
            if let Some(constant) = self.resolve_constant(path) {
                return self.literal_typed(&constant.value, Some(constant.ty));
            }
            if let Some(constant) = Self::math_constant_expr(name) {
                return Ok(constant.into());
            }
            return Err(Diagnostic::error(
                "N001",
                format!("the native backend cannot use `{name}` as a value"),
                span,
            )
            .with_help("functions can be called; closures and function values need `--fused`"));
        }
        if let Some(constant) = self.resolve_constant(path) {
            return self.literal_typed(&constant.value, Some(constant.ty));
        }
        if path.len() == 2 && path[0] == "Json" && path[1] == "Null" {
            return Ok("m_rt_json_null()".into());
        }
        if path.len() >= 2 {
            let enum_path = &path[..path.len() - 1];
            let variant = path.last().map(String::as_str).unwrap_or("");
            if let Some(enum_index) = self.resolve_enum_in(self.current_module, enum_path) {
                if let Some(constant) = self.enum_unit_value(enum_index, variant) {
                    return Ok(constant);
                }
            }
        }
        if !path.is_empty() {
            if let Some(local) = self.lookup(&path[0]) {
                let (code, _) =
                    self.field_chain(local.c_name.clone(), local.ty, &path[1..], span)?;
                return Ok(code);
            }
            if let Some(global) = self.globals.get(&path[0]) {
                let (code, _) =
                    self.field_chain(global.c_name.clone(), global.ty, &path[1..], span)?;
                return Ok(code);
            }
        }
        let constant = if path.len() == 1 {
            Self::math_constant_expr(&path[0])
        } else if path.len() == 3 && path[0] == "std" && path[1] == "math" {
            Self::math_constant_expr(&path[2])
        } else {
            None
        };
        if let Some(constant) = constant {
            return Ok(constant.into());
        }
        Err(Diagnostic::error(
            "N001",
            format!(
                "the native backend cannot use `{}` as a value",
                path.join(".")
            ),
            span,
        ))
    }

    fn struct_literal(
        &mut self,
        fields: &[(String, Expr)],
        expected: Option<CType>,
        span: Span,
    ) -> Cg<String> {
        let ty = match expected {
            Some(ty) => ty,
            None => self.ty(&Expr {
                kind: ExprKind::Object(fields.to_vec()),
                span,
            })?,
        };
        let CType::Struct(index) = ty else {
            return Err(self.unsupported("this record literal in the native backend", span));
        };
        let c_name = self.c_type_name(CType::Struct(index));
        let mut parts = Vec::new();
        let struct_fields = self.structs[index].fields.clone();
        let defaults = self.structs[index].defaults.clone();
        for (name, field_ty) in &struct_fields {
            let value_code =
                if let Some((_, value)) = fields.iter().find(|(field, _)| field == name) {
                    self.coerce_expr(value, *field_ty)?
                } else if let Some(default) = defaults.get(name) {
                    let default = default.clone();
                    self.coerce_expr(&default, *field_ty)?
                } else {
                    self.default_code(*field_ty)?
                };
            parts.push(format!(".{} = {value_code}", c_field_name(name)));
        }
        Ok(format!("({c_name}){{ {} }}", parts.join(", ")))
    }

    fn literal_or_expr(&mut self, expr: &Expr, expected: Option<CType>) -> Cg<String> {
        match expected {
            Some(expected) => self.coerce_expr(expr, expected),
            None => self.expr(expr),
        }
    }

    fn literal_typed(&mut self, expr: &Expr, expected: Option<CType>) -> Cg<String> {
        match &expr.kind {
            ExprKind::Int(value) => Ok(format!("INT64_C({value})")),
            ExprKind::Float(value) => Ok(format!("({:?})", value)),
            ExprKind::Bool(value) => Ok(if *value { "true" } else { "false" }.into()),
            ExprKind::Text(parts) => self.emit_text(parts),
            ExprKind::Object(fields) => self.struct_literal(fields, expected, expr.span),
            ExprKind::StructLit { fields, .. } => self.struct_literal(fields, expected, expr.span),
            _ => Err(self.unsupported("this constant value", expr.span)),
        }
    }

    fn helper_constructor(&self, name: &str) -> Option<(&'static str, Vec<&'static str>)> {
        match name {
            "vector2" => Some(("Vector2", vec!["x", "y"])),
            "rectangle" => Some(("Rectangle", vec!["x", "y", "width", "height"])),
            "color" => Some(("Color", vec!["r", "g", "b", "a"])),
            _ => None,
        }
    }

    fn call_helper_constructor(
        &mut self,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        let Some((struct_name, fields)) = self.helper_constructor(name) else {
            return Ok(None);
        };
        if self.resolve_function(&[name.to_string()]).is_some() {
            return Ok(None);
        }
        let Some(index) = self.resolve_struct_in(None, &[struct_name.to_string()]) else {
            return Ok(None);
        };
        let struct_fields = self.structs[index].fields.clone();
        if args.len() > fields.len() || args.is_empty() {
            return Err(self.unsupported("this helper constructor call", span));
        }
        let mut parts = Vec::new();
        for (field_name, field_ty) in struct_fields {
            if let Some(arg) = args
                .iter()
                .zip(fields.iter())
                .find(|(_, expected)| **expected == field_name)
                .map(|(arg, _)| arg)
            {
                let value = self.coerce_expr(&arg.value, field_ty)?;
                parts.push(format!(".{} = {value}", c_field_name(&field_name)));
            } else if field_name == "a" && struct_name == "Color" {
                parts.push(format!(".a = {}", self.default_code(field_ty)?));
            } else {
                parts.push(format!(
                    ".{} = {}",
                    c_field_name(&field_name),
                    self.default_code(field_ty)?
                ));
            }
        }
        Ok(Some(format!(
            "({}){{ {} }}",
            self.structs[index].c_name,
            parts.join(", ")
        )))
    }

    fn call(&mut self, callee: &Expr, args: &[Arg], expr: &Expr) -> Cg<String> {
        let Some(path) = callee_path(callee) else {
            return Err(self.unsupported(
                "calling a computed value in the native backend",
                callee.span,
            ));
        };
        if path.len() == 1 {
            if self.generic_structs.contains_key(&path[0]) {
                return self.call_generic_struct_constructor(&path[0], &[], args, expr);
            }
            if self.resolve_function(&path).is_none() {
                if let Some(index) = self.resolve_struct_in(self.current_module, &path) {
                    let def = &self.structs[index];
                    let class_like = !def.constructors.is_empty()
                        || !def.auto_params.is_empty()
                        || (!args.is_empty() && def.fields.len() >= args.len());
                    if class_like {
                        return self.class_construct(index, args, expr.span);
                    }
                }
            }
        }
        if path.len() == 2 {
            if let Some(enum_index) = self.resolve_enum_in(self.current_module, &path[..1]) {
                let variant = &path[1];
                if self.enums[enum_index].variants.contains_key(variant) {
                    let variant_fields = self.enums[enum_index]
                        .variant_fields
                        .get(variant)
                        .cloned()
                        .unwrap_or_default();
                    if args.len() != variant_fields.len() {
                        return Err(self.unsupported(
                            &format!("payload enum construction for `{variant}` with this argument count"),
                            expr.span,
                        ));
                    }
                    let mut fields = Vec::new();
                    for (position, arg) in args.iter().enumerate() {
                        if arg.name.is_some() {
                            return Err(self.unsupported("named enum arguments", arg.value.span));
                        }
                        fields.push((variant_fields[position].0.clone(), arg.value.clone()));
                    }
                    return self.payload_enum_value(enum_index, variant, &fields, expr.span);
                }
            }
        }
        if path.len() == 3 && path[0] == "std" && path[1] == "math" {
            if let Some(code) = self.call_math(&path[2], args, expr.span)? {
                return Ok(code);
            }
            return self.call_user(&path, args, expr);
        }
        if path.len() == 1 && path[0] == "isolate" {
            return self.isolate_call(&args[0], expr.span);
        }
        if path.len() == 2 {
            if let Some(code) = self.call_ext_static(&path, args, expr.span)? {
                return Ok(code);
            }
            if path[0] == "ArgParser" && path[1] == "new" {
                let name_arg = self.coerce_expr(&args[0].value, CType::Text)?;
                let description = self.coerce_expr(&args[1].value, CType::Text)?;
                return Ok(format!("m_rt_cli_parser_new({name_arg}, {description})"));
            }
            if path[0] == "Json" && path[1] == "isValid" {
                let text = self.coerce_expr(&args[0].value, CType::Text)?;
                let helper = self.add_helper("static bool @H@(MStr *text) { bool ok = false; m_rt_json_parse(text, &ok); return ok; }\n".into());
                return Ok(format!("{helper}({text})"));
            }
        }
        if path.len() == 3 && path[0] == "std" {
            if let Some(code) = self.call_std_ext(&path[1], &path[2], args, expr.span)? {
                return Ok(code);
            }
        }
        if path.len() == 2 && (path[0] == "Int" || path[0] == "Float") && path[1] == "parse" {
            if args.len() != 1 {
                return Err(self.unsupported("`parse` without exactly one argument", expr.span));
            }
            let text = self.as_text(&args[0].value)?;
            let Some(parse_enum) = self.main_enums.get("ParseError").copied() else {
                return Err(self.unsupported("the `ParseError` type", expr.span));
            };
            let value_ty = if path[0] == "Int" {
                CType::Int
            } else {
                CType::Float
            };
            let result_id = self.result_type(value_ty, self.enum_ctype(parse_enum));
            self.counter += 1;
            let invalid = self.enum_variant_value(
                parse_enum,
                "Invalid",
                &[(
                    "message".to_string(),
                    format!(
                        "m_concat(m_text(\"`\"), m_concat(text, m_text(\"` is not a {}\")))",
                        if path[0] == "Int" {
                            "integer"
                        } else {
                            "number"
                        }
                    ),
                )],
            );
            let ok_code = if path[0] == "Int" {
                "m_res_@R@_ok(value)"
            } else {
                "m_res_@R@_ok(value)"
            };
            let body = if path[0] == "Int" {
                format!(
                    "static mres_{result_id} @H@(MStr *text) {{\n    const char *s = text->data;\n    size_t len = text->len;\n    while (len > 0 && (unsigned char)*s <= ' ') {{ s++; len--; }}\n    while (len > 0 && (unsigned char)s[len - 1] <= ' ') len--;\n    char buffer[128];\n    if (len == 0 || len >= sizeof(buffer)) return m_res_{result_id}_err({invalid});\n    memcpy(buffer, s, len);\n    buffer[len] = '\\0';\n    errno = 0;\n    char *end = NULL;\n    long long parsed = strtoll(buffer, &end, 10);\n    if (errno == ERANGE || end == buffer || *end != '\\0') return m_res_{result_id}_err({invalid});\n    int64_t value = (int64_t)parsed;\n    return m_res_{result_id}_ok(value);\n}}\n"
                )
            } else {
                format!(
                    "static mres_{result_id} @H@(MStr *text) {{\n    const char *s = text->data;\n    size_t len = text->len;\n    while (len > 0 && (unsigned char)*s <= ' ') {{ s++; len--; }}\n    while (len > 0 && (unsigned char)s[len - 1] <= ' ') len--;\n    char buffer[256];\n    if (len == 0 || len >= sizeof(buffer)) return m_res_{result_id}_err({invalid});\n    memcpy(buffer, s, len);\n    buffer[len] = '\\0';\n    errno = 0;\n    char *end = NULL;\n    double value = strtod(buffer, &end);\n    if (errno == ERANGE || end == buffer || *end != '\\0') return m_res_{result_id}_err({invalid});\n    return m_res_{result_id}_ok(value);\n}}\n"
                )
            };
            let _ = ok_code;
            let helper = self.add_helper(body);
            return Ok(format!("{helper}({text})"));
        }
        if path.len() == 2 && path[0] == "Map" && path[1] == "new" {
            let ty = self.ty(expr)?;
            let CType::Map(id) = ty else {
                return Err(self.unsupported("this `Map.new`", expr.span));
            };
            let ctor = self.map_ctor_helper(id)?;
            return Ok(format!("{ctor}()"));
        }
        if path.len() == 2
            && matches!(
                path[0].as_str(),
                "Set" | "Queue" | "Stack" | "Deque" | "Iterator"
            )
            && (path[1] == "new" || path[1] == "of")
        {
            let inferred = {
                let elem = match args.first() {
                    Some(arg) => self
                        .expr_type_robust(&arg.value)
                        .or_else(|| self.ty(&arg.value).ok())
                        .unwrap_or(CType::Int),
                    None => CType::Int,
                };
                match path[0].as_str() {
                    "Set" => CType::Set(self.intern_elem(elem)),
                    "Queue" => CType::Queue(self.intern_elem(elem)),
                    "Stack" => CType::Stack(self.intern_elem(elem)),
                    "Deque" => CType::Deque(self.intern_elem(elem)),
                    _ => CType::Iterator(self.intern_elem(elem)),
                }
            };
            let same_kind = match self.ty(expr) {
                Ok(CType::Set(_)) if path[0] == "Set" => true,
                Ok(CType::Queue(_)) if path[0] == "Queue" => true,
                Ok(CType::Stack(_)) if path[0] == "Stack" => true,
                Ok(CType::Deque(_)) if path[0] == "Deque" => true,
                Ok(CType::Iterator(_)) if path[0] == "Iterator" => true,
                _ => false,
            };
            let ty = if same_kind { self.ty(expr)? } else { inferred };
            let id = match ty {
                CType::Set(i)
                | CType::Queue(i)
                | CType::Stack(i)
                | CType::Deque(i)
                | CType::Iterator(i) => i,
                _ => return Err(self.unsupported("this collection constructor", expr.span)),
            };
            let inner = self.elem_types.borrow()[id];
            let inner_c = self.c_type_name(inner);
            let c_name = self.c_type_name(ty);
            let ctor = match ty {
                CType::Set(_) => {
                    let h = self.hash_helper(inner)?;
                    let e = self.eq_helper(inner)?;
                    format!("(mset_{id} *)m_rt_set_new(sizeof({inner_c}), {h}, {e})")
                }
                CType::Queue(_) | CType::Stack(_) | CType::Deque(_) => {
                    format!("(mdeque_{id} *)m_rt_deque_new(sizeof({inner_c}))")
                }
                _ => format!("(miter_{id} *)m_rt_iter_new(sizeof({inner_c}))"),
            };
            let temp = self.bind("collection", ty);
            self.line(&format!("{c_name} {temp} = {ctor};"));
            if path[1] == "of" {
                let push = match ty {
                    CType::Set(_) => {
                        format!("if (true) {{ {inner_c} item = e; m_rt_set_add({temp}, &item); }}")
                    }
                    CType::Queue(_) | CType::Stack(_) | CType::Deque(_) => format!(
                        "if (true) {{ {inner_c} item = e; m_rt_deque_push_back({temp}, &item); }}"
                    ),
                    _ => format!(
                        "if (true) {{ {inner_c} item = e; m_rt_iter_push({temp}, &item); }}"
                    ),
                };
                for arg in args {
                    let value = self.coerce_expr(&arg.value, inner)?;
                    let statement = push.replace("= e;", &format!("= {value};"));
                    self.line(&statement);
                }
            }
            return Ok(temp);
        }
        if path.len() == 2
            && path[0] == "Json"
            && (path[1] == "parse" || path[1] == "stringify" || path[1] == "encode")
        {
            let Some(json_enum) = self.main_enums.get("JsonError").copied() else {
                return Err(self.unsupported("the `JsonError` type", expr.span));
            };
            let err_ty = self.enum_ctype(json_enum);
            match path[1].as_str() {
                "parse" => {
                    if args.len() != 1 {
                        return Err(
                            self.unsupported("`Json.parse` without one argument", expr.span)
                        );
                    }
                    let text = self.coerce_expr(&args[0].value, CType::Text)?;
                    let id = self.result_type(CType::Json, err_ty);
                    let helper = self.add_res_helper(id, "MStr *text", &format!("    bool ok = false;\n    MJson *value = m_rt_json_parse(text, &ok);\n    if (ok) return m_res_{id}_ok(value);\n    const char *message = m_rt_json_last_error();\n    return m_res_{id}_err(m_rt_gen_json_error(m_text(message ? message : \"invalid JSON\")));"));
                    return Ok(format!("{helper}({text})"));
                }
                "stringify" => {
                    if args.is_empty() || args.len() > 2 {
                        return Err(self.unsupported("`Json.stringify` argument count", expr.span));
                    }
                    let value = self.coerce_expr(&args[0].value, CType::Json)?;
                    let pretty = if let Some(arg) = args.get(1) {
                        self.coerce_expr(&arg.value, CType::Bool)?
                    } else {
                        "false".to_string()
                    };
                    let id = self.result_type(CType::Text, err_ty);
                    let helper = self.add_res_helper(id, "MJson *value, bool pretty", &format!("    MStr *out = pretty ? m_rt_json_stringify_pretty(value) : m_rt_json_stringify(value);\n    return m_res_{id}_ok(out);"));
                    return Ok(format!("{helper}({value}, {pretty})"));
                }
                _ => {
                    if args.len() != 1 {
                        return Err(
                            self.unsupported("`Json.encode` without one argument", expr.span)
                        );
                    }
                    let ty = self.ty(&args[0].value)?;
                    let value = self.expr(&args[0].value)?;
                    let encoder = self.json_encode_helper(ty)?;
                    let id = self.result_type(CType::Text, err_ty);
                    let helper = self.add_res_helper(id, &format!("{} value", self.c_type_name(ty)), &format!("    MJson *encoded = {encoder}(value);\n    if (!encoded) encoded = m_rt_json_null();\n    return m_res_{id}_ok(m_rt_json_stringify(encoded));"));
                    return Ok(format!("{helper}({value})"));
                }
            }
        }
        if path.len() == 2 && path[0] == "TextBuilder" && path[1] == "new" {
            return Ok("m_rt_tb_new()".into());
        }
        if path.len() == 2 && path[0] == "Regex" && path[1] == "new" {
            if args.len() != 1 {
                return Err(self.unsupported("`Regex.new` without one pattern", expr.span));
            }
            let pattern = self.coerce_expr(&args[0].value, CType::Text)?;
            let Some(parse_enum) = self.main_enums.get("ParseError").copied() else {
                return Err(self.unsupported("the `ParseError` type", expr.span));
            };
            let id = self.result_type(CType::Regex, self.enum_ctype(parse_enum));
            let helper = self.add_res_helper(id, "MStr *pattern", &format!("    bool ok = false;\n    MRx *regex = m_rt_regex_new(pattern, &ok);\n    if (ok) return m_res_{id}_ok(regex);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid regular expression\");\n    return m_res_{id}_err(m_rt_gen_parse_error(message));"));
            return Ok(format!("{helper}({pattern})"));
        }
        if path.len() == 2 && path[0] == "List" && (path[1] == "new" || path[1] == "of") {
            let inferred_arg = match args.first() {
                Some(arg) => Some(self.intern_list(self.ty(&arg.value)?)),
                None => None,
            };
            let table_ty = self
                .ty(expr)
                .ok()
                .filter(|ty| self.list_info(*ty).is_some());
            let ty = match (inferred_arg, table_ty) {
                (Some(inferred), Some(table)) => {
                    let inferred_elem = self.list_info(inferred).map(|(elem, _, _, _)| elem);
                    let table_elem = self.list_info(table).map(|(elem, _, _, _)| elem);
                    if inferred_elem == table_elem
                        || matches!(
                            (inferred_elem, table_elem),
                            (Some(CType::Int), Some(CType::Float))
                        )
                    {
                        table
                    } else {
                        inferred
                    }
                }
                (Some(inferred), None) => inferred,
                (None, Some(table)) => table,
                (None, None) => self.intern_list(CType::Text),
            };
            let Some((element, prefix, _, _)) = self.list_info(ty) else {
                return Err(self.unsupported("this `List` constructor", expr.span));
            };
            if path[1] == "new" {
                if !args.is_empty() {
                    return Err(self.unsupported("`List.new` with arguments", expr.span));
                }
                return Ok(format!("{prefix}_empty()"));
            }
            let mut codes = Vec::new();
            for arg in args {
                if arg.name.is_some() {
                    return Err(
                        self.unsupported("named arguments in the native backend", arg.value.span)
                    );
                }
                codes.push(self.coerce_expr(&arg.value, element)?);
            }
            if codes.is_empty() {
                return Ok(format!("{prefix}_empty()"));
            }
            return Ok(format!(
                "{prefix}_of({}, ({}[]){{{}}})",
                codes.len(),
                self.c_type_name(element),
                codes.join(", ")
            ));
        }
        if path.len() == 3 && path[0] == "std" {
            if let Some(code) = self.call_std_namespace(&path[1], &path[2], args, expr.span)? {
                return Ok(code);
            }
        }
        if path.len() != 1 {
            return self.call_user(&path, args, expr);
        }
        let name = &path[0];
        if let Some(code) = self.call_helper_constructor(name, args, expr.span)? {
            return Ok(code);
        }
        if !matches!(name.as_str(), "print" | "eprintln" | "panic" | "assert")
            && self.resolve_function(&path).is_some()
        {
            return self.call_user(&path, args, expr);
        }
        if let Some(code) = self.call_math(name, args, expr.span)? {
            return Ok(code);
        }
        match name.as_str() {
            "print" | "eprintln" => {
                if args.len() != 1 {
                    return Err(self.unsupported("`print` without exactly one argument", expr.span));
                }
                let value = self.expr(&args[0].value)?;
                let ty = self.ty(&args[0].value)?;
                let Some(formatted) = self.format_expr(ty, &value) else {
                    return Err(self.unsupported(
                        "printing this value type in the native backend",
                        args[0].value.span,
                    ));
                };
                let function = if name == "print" {
                    "m_print_text"
                } else {
                    "m_eprint_text"
                };
                Ok(format!("{function}({formatted})"))
            }
            "input" => {
                if let Some(arg) = args.first() {
                    let value = self.coerce_expr(&arg.value, CType::Text)?;
                    let _ = format!("m_rt_stdout_write({value})");
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{\n    bool present = false;\n    MStr *line = m_rt_io_read_line(&present);\n    if (present) return m_opt_{opt}_some(line);\n    return m_opt_{opt}_none();\n}}\n"));
                    return Ok(format!(
                        "(m_rt_stdout_write({value}), m_opt_{opt}_or({helper}(), m_text(\"\")))"
                    ));
                }
                let opt = self.option_type(CType::Text);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{\n    bool present = false;\n    MStr *line = m_rt_io_read_line(&present);\n    if (present) return m_opt_{opt}_some(line);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("m_opt_{opt}_or({helper}(), m_text(\"\"))"))
            }
            "readLine" => {
                let opt = self.option_type(CType::Text);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{\n    bool present = false;\n    MStr *line = m_rt_io_read_line(&present);\n    if (present) return m_opt_{opt}_some(line);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(format!("{helper}()"))
            }
            "readAll" => Ok("m_rt_io_read_all()".into()),
            "write" | "writeln" | "println" | "writeLine" | "eprint" | "eprintln" => {
                if args.len() != 1 {
                    return Err(self.unsupported(
                        &format!("`{name}` without exactly one argument"),
                        expr.span,
                    ));
                }
                let value = self.expr(&args[0].value)?;
                let ty = self.ty(&args[0].value)?;
                let Some(formatted) = self.format_expr(ty, &value) else {
                    return Err(self.unsupported(
                        "writing this value type in the native backend",
                        args[0].value.span,
                    ));
                };
                let newline = name != "write" && name != "eprint";
                let is_err = name.starts_with('e');
                let function = match (is_err, newline) {
                    (false, false) => "m_rt_stdout_write",
                    (false, true) => "m_rt_stdout_writeln",
                    (true, false) => "m_rt_stderr_write",
                    (true, true) => "m_rt_stderr_writeln",
                };
                Ok(format!("{function}({formatted})"))
            }
            "flush" => Ok("m_rt_stdout_flush()".into()),
            "panic" => {
                if args.len() != 1 {
                    return Err(self.unsupported("`panic` without one argument", expr.span));
                }
                let message = self.as_text(&args[0].value)?;
                Ok(format!("m_panic({message})"))
            }
            "assert" => {
                if args.is_empty() {
                    return Err(self.unsupported("`assert` without a condition", expr.span));
                }
                let condition = self.expr(&args[0].value)?;
                let message = match args.get(1) {
                    Some(arg) => self.as_text(&arg.value)?,
                    None => "m_text(\"assertion failed\")".to_string(),
                };
                Ok(format!("m_assert({condition}, {message})"))
            }
            _ => self.call_user(&path, args, expr),
        }
    }

    fn math_constant_expr(name: &str) -> Option<&'static str> {
        match name {
            "PI" => Some("(3.141592653589793)"),
            "TAU" => Some("(6.283185307179586)"),
            "E" => Some("(2.718281828459045)"),
            _ => None,
        }
    }

    fn math_call_type(&self, name: &str, args: &[Arg]) -> Option<CType> {
        match name {
            "abs" | "min" | "max" | "clamp" => args
                .first()
                .and_then(|arg| self.ty(&arg.value).ok())
                .filter(|ty| matches!(ty, CType::Int | CType::Float)),
            "gcd" | "lcm" | "factorial" | "randomInt" => Some(CType::Int),
            "isPrime" | "isNaN" | "isInfinite" | "randomBool" => Some(CType::Bool),
            "seed" => Some(CType::Unit),
            "sqrt" | "cbrt" | "pow" | "exp" | "ln" | "log" | "log2" | "log10" | "sin" | "cos"
            | "tan" | "asin" | "acos" | "atan" | "atan2" | "sinh" | "cosh" | "tanh" | "floor"
            | "ceil" | "round" | "trunc" | "hypot" | "sign" | "lerp" | "inverseLerp" | "remap"
            | "smoothstep" | "degrees" | "radians" | "fract" | "wrap" | "roundTo"
            | "moveTowards" | "random" | "randomRange" | "randomNormal" | "randomGaussian"
            | "noise" | "noise2" | "perlin" | "perlin2" | "fbm" | "fbm1" => Some(CType::Float),
            "approxEqual" => Some(CType::Bool),
            "shuffle" => args
                .first()
                .and_then(|a| self.expr_type_robust(&a.value))
                .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok())),
            "randomChoice" => {
                let list_ty = args
                    .first()
                    .and_then(|a| self.expr_type_robust(&a.value))
                    .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok()))?;
                let (element, _, _, _) = self.list_info(list_ty)?;
                Some(CType::Option(self.option_type(element)))
            }
            _ => None,
        }
    }

    fn math_float_arg(&mut self, args: &[Arg], index: usize, name: &str, span: Span) -> Cg<String> {
        let Some(arg) = args.get(index) else {
            return Err(self.unsupported(&format!("`std.math.{name}` argument {index}"), span));
        };
        self.coerce_expr(&arg.value, CType::Float)
    }

    fn math_int_arg(&mut self, args: &[Arg], index: usize, name: &str, span: Span) -> Cg<String> {
        let Some(arg) = args.get(index) else {
            return Err(self.unsupported(&format!("`std.math.{name}` argument {index}"), span));
        };
        self.coerce_expr(&arg.value, CType::Int)
    }

    fn call_math(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let code = match name {
            "abs" => {
                let Some(arg) = args.first() else {
                    return Err(self.unsupported("`std.math.abs` argument", span));
                };
                let code = self.expr(&arg.value)?;
                match self.ty(&arg.value)? {
                    CType::Int => format!("m_math_abs_i({code})"),
                    CType::Float => format!("fabs({code})"),
                    _ => return Err(self.unsupported("`std.math.abs` argument type", span)),
                }
            }
            "min" | "max" | "clamp" => {
                let Some(first) = args.first() else {
                    return Err(self.unsupported(&format!("`std.math.{name}` argument"), span));
                };
                let ty = self.ty(&first.value)?;
                let count = if name == "clamp" { 3 } else { 2 };
                let mut values = Vec::new();
                for index in 0..count {
                    values.push(self.math_float_or_int_arg(args, index, ty, name, span)?);
                }
                let (a, b) = (values[0].clone(), values[1].clone());
                match (name, ty) {
                    ("min", CType::Int) => format!("m_math_min_i({a}, {b})"),
                    ("max", CType::Int) => format!("m_math_max_i({a}, {b})"),
                    ("min", CType::Float) => format!("fmin({a}, {b})"),
                    ("max", CType::Float) => format!("fmax({a}, {b})"),
                    ("clamp", CType::Int) => {
                        format!("m_math_clamp_i({a}, {b}, {})", values[2])
                    }
                    ("clamp", CType::Float) => {
                        format!("m_math_clamp({a}, {b}, {})", values[2])
                    }
                    _ => return Err(self.unsupported("this std.math function", span)),
                }
            }
            "log" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let base = self.math_float_arg(args, 1, name, span)?;
                format!("m_math_log({value}, {base})")
            }
            "fract" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                format!("m_math_fract({value})")
            }
            "wrap" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let min = self.math_float_arg(args, 1, name, span)?;
                let max = self.math_float_arg(args, 2, name, span)?;
                format!("m_math_wrap({value}, {min}, {max})")
            }
            "roundTo" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let digits = self.math_int_arg(args, 1, name, span)?;
                format!("m_math_round_to({value}, {digits})")
            }
            "approxEqual" => {
                let a = self.math_float_arg(args, 0, name, span)?;
                let b = self.math_float_arg(args, 1, name, span)?;
                let epsilon = self.math_float_arg(args, 2, name, span)?;
                format!("m_math_approx_equal({a}, {b}, {epsilon})")
            }
            "moveTowards" => {
                let current = self.math_float_arg(args, 0, name, span)?;
                let target = self.math_float_arg(args, 1, name, span)?;
                let limit = self.math_float_arg(args, 2, name, span)?;
                format!("m_math_move_towards({current}, {target}, {limit})")
            }
            "shuffle" => {
                let Some(arg) = args.first() else {
                    return Err(self.unsupported("`std.math.shuffle` argument", span));
                };
                let list_ty = self.ty(&arg.value)?;
                let Some((element, prefix, c_name, _)) = self.list_info(list_ty) else {
                    return Err(self.unsupported("`std.math.shuffle` needs a list", span));
                };
                let elem_c = self.c_type_name(element);
                let recv = self.expr(&arg.value)?;
                let helper = self.add_helper(format!("static {c_name} @H@({c_name} list) {{\n    {c_name} out = {prefix}_slice(list, 0, list.len);\n    for (size_t i = out.len; i > 1; i--) {{\n        size_t j = (size_t)m_math_random_int(0, (int64_t)(i - 1));\n        {elem_c} temp = out.items[i - 1]; out.items[i - 1] = out.items[j]; out.items[j] = temp;\n    }}\n    return out;\n}}\n"));
                return Ok(Some(format!("{helper}({recv})")));
            }
            "randomChoice" => {
                let Some(arg) = args.first() else {
                    return Err(self.unsupported("`std.math.randomChoice` argument", span));
                };
                let list_ty = self.ty(&arg.value)?;
                let Some((element, _, c_name, _)) = self.list_info(list_ty) else {
                    return Err(self.unsupported("`std.math.randomChoice` needs a list", span));
                };
                let elem_c = self.c_type_name(element);
                let opt = self.option_type(element);
                let recv = self.expr(&arg.value)?;
                let helper = self.add_helper(format!("static mopt_{opt} @H@({c_name} list) {{\n    if (!list.len) return m_opt_{opt}_none();\n    size_t index = (size_t)m_math_random_int(0, (int64_t)(list.len - 1));\n    return m_opt_{opt}_some(list.items[index]);\n}}\n"));
                let _ = elem_c;
                return Ok(Some(format!("{helper}({recv})")));
            }
            "sqrt" | "cbrt" | "exp" | "ln" | "log2" | "log10" | "sin" | "cos" | "tan" | "asin"
            | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "floor" | "ceil" | "round" | "trunc"
            | "sign" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let function = match name {
                    "sqrt" => "sqrt",
                    "cbrt" => "cbrt",
                    "exp" => "exp",
                    "ln" => "log",
                    "log2" => "log2",
                    "log10" => "log10",
                    "sin" => "sin",
                    "cos" => "cos",
                    "tan" => "tan",
                    "asin" => "asin",
                    "acos" => "acos",
                    "atan" => "atan",
                    "sinh" => "sinh",
                    "cosh" => "cosh",
                    "tanh" => "tanh",
                    "floor" => "floor",
                    "ceil" => "ceil",
                    "round" => "round",
                    "trunc" => "trunc",
                    "sign" => "m_math_sign",
                    _ => unreachable!(),
                };
                format!("{function}({value})")
            }
            "pow" | "atan2" | "hypot" => {
                let a = self.math_float_arg(args, 0, name, span)?;
                let b = self.math_float_arg(args, 1, name, span)?;
                let function = match name {
                    "pow" => "pow",
                    "atan2" => "atan2",
                    "hypot" => "hypot",
                    _ => unreachable!(),
                };
                format!("{function}({a}, {b})")
            }
            "degrees" | "radians" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let factor = if name == "degrees" {
                    "57.29577951308232"
                } else {
                    "0.017453292519943295"
                };
                format!("({value} * {factor})")
            }
            "isNaN" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                format!("(isnan({value}) != 0)")
            }
            "isInfinite" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                format!("(isinf({value}) != 0)")
            }
            "lerp" | "inverseLerp" | "smoothstep" => {
                let a = self.math_float_arg(args, 0, name, span)?;
                let b = self.math_float_arg(args, 1, name, span)?;
                let c = self.math_float_arg(args, 2, name, span)?;
                let function = match name {
                    "lerp" => "m_math_lerp",
                    "inverseLerp" => "m_math_inverse_lerp",
                    "smoothstep" => "m_math_smoothstep",
                    _ => unreachable!(),
                };
                format!("{function}({a}, {b}, {c})")
            }
            "remap" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let in_min = self.math_float_arg(args, 1, name, span)?;
                let in_max = self.math_float_arg(args, 2, name, span)?;
                let out_min = self.math_float_arg(args, 3, name, span)?;
                let out_max = self.math_float_arg(args, 4, name, span)?;
                format!("m_math_remap({value}, {in_min}, {in_max}, {out_min}, {out_max})")
            }
            "gcd" | "lcm" => {
                let a = self.math_int_arg(args, 0, name, span)?;
                let b = self.math_int_arg(args, 1, name, span)?;
                let function = if name == "gcd" {
                    "m_math_gcd"
                } else {
                    "m_math_lcm"
                };
                format!("{function}({a}, {b})")
            }
            "isPrime" => {
                let value = self.math_int_arg(args, 0, name, span)?;
                format!("m_math_is_prime({value})")
            }
            "factorial" => {
                let value = self.math_int_arg(args, 0, name, span)?;
                format!("m_math_factorial({value})")
            }
            "seed" => {
                let value = self.math_int_arg(args, 0, name, span)?;
                format!("m_math_seed({value})")
            }
            "random" => "m_math_random()".into(),
            "randomBool" => "m_math_random_bool()".into(),
            "randomGaussian" => "m_math_random_gaussian()".into(),
            "randomRange" => {
                let min = self.math_float_arg(args, 0, name, span)?;
                let max = self.math_float_arg(args, 1, name, span)?;
                format!("m_math_random_range({min}, {max})")
            }
            "randomNormal" => {
                let mean = self.math_float_arg(args, 0, name, span)?;
                let stddev = self.math_float_arg(args, 1, name, span)?;
                format!("m_math_random_normal({mean}, {stddev})")
            }
            "randomInt" => {
                let min = self.math_int_arg(args, 0, name, span)?;
                let max = self.math_int_arg(args, 1, name, span)?;
                format!("m_math_random_int({min}, {max})")
            }
            "noise" | "perlin" => {
                let value = self.math_float_arg(args, 0, name, span)?;
                let function = if name == "noise" {
                    "m_math_noise"
                } else {
                    "m_math_perlin"
                };
                format!("{function}({value})")
            }
            "noise2" | "perlin2" => {
                let x = self.math_float_arg(args, 0, name, span)?;
                let y = self.math_float_arg(args, 1, name, span)?;
                let function = if name == "noise2" {
                    "m_math_noise2"
                } else {
                    "m_math_perlin2"
                };
                format!("{function}({x}, {y})")
            }
            "fbm" => {
                let x = self.math_float_arg(args, 0, name, span)?;
                let y = self.math_float_arg(args, 1, name, span)?;
                let octaves = match args.get(2) {
                    Some(_) => self.math_int_arg(args, 2, name, span)?,
                    None => "INT64_C(4)".into(),
                };
                format!("m_math_fbm({x}, {y}, {octaves})")
            }
            "fbm1" => {
                let x = self.math_float_arg(args, 0, name, span)?;
                let octaves = match args.get(1) {
                    Some(_) => self.math_int_arg(args, 1, name, span)?,
                    None => "INT64_C(4)".into(),
                };
                format!("m_math_fbm1({x}, {octaves})")
            }
            _ => return Ok(None),
        };
        Ok(Some(code))
    }

    fn math_float_or_int_arg(
        &mut self,
        args: &[Arg],
        index: usize,
        ty: CType,
        name: &str,
        span: Span,
    ) -> Cg<String> {
        match ty {
            CType::Int => self.math_int_arg(args, index, name, span),
            CType::Float => self.math_float_arg(args, index, name, span),
            _ => Err(self.unsupported("this std.math argument type", span)),
        }
    }

    fn std_call_type(&self, namespace: &str, name: &str, args: &[Arg]) -> Option<CType> {
        match namespace {
            "fs" => match name {
                "join" | "resolve" | "separator" | "normalize" => Some(CType::Text),
                "isAbsolute" => Some(CType::Bool),
                "components" => Some(CType::TextList),
                "parent" | "fileName" | "fileStem" | "extension" => {
                    Some(CType::Option(self.option_type(CType::Text)))
                }
                _ => None,
            },
            "sys" => match name {
                "osName" | "arch" | "family" | "pathSeparator" | "lineSeparator" | "tempDir" => {
                    Some(CType::Text)
                }
                "cpuCount" => Some(CType::Int),
                "env" => Some(CType::Option(self.option_type(CType::Text))),
                _ => None,
            },
            "time" => match name {
                "formatIso" | "formatDuration" => Some(CType::Text),
                "year" | "month" | "day" | "hour" | "minute" | "second" | "millisecond"
                | "weekday" | "dayOfYear" | "startOfDay" | "daysInMonth" => Some(CType::Int),
                "isLeapYear" => Some(CType::Bool),
                "parseIso" | "fromParts" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(
                        self.result_type(CType::Int, self.enum_ctype(parse_enum)),
                    ))
                }
                _ => None,
            },
            "text" => match name {
                "trim" | "toLower" | "toUpper" | "join" | "repeat" | "replace" => Some(CType::Text),
                "split" | "splitWhitespace" | "lines" | "chars" => Some(CType::TextList),
                "regexFindAll" | "regexSplit" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(
                        self.result_type(CType::TextList, self.enum_ctype(parse_enum)),
                    ))
                }
                "bytes" | "encodeUtf8" | "encodeUtf16" | "encodeUtf32Le" | "encodeUtf32Be"
                | "codePoints" | "encodeHexBytes" | "encodeBase64Bytes" => Some(CType::IntList),
                "normalizeNfc" | "normalizeNfd" | "stripAccents" => Some(CType::Text),
                "contains" | "startsWith" | "endsWith" | "regexIsValid" | "isDigit"
                | "isLetter" | "isAlphabetic" | "isUppercase" | "isLowercase" | "isWhitespace" => {
                    Some(CType::Bool)
                }
                "regexMatch" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(
                        self.result_type(CType::Bool, self.enum_ctype(parse_enum)),
                    ))
                }
                "charAt" => Some(CType::Option(self.option_type(CType::Text))),
                "regexFind" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(self.result_type(
                        CType::Option(self.option_type(CType::Text)),
                        self.enum_ctype(parse_enum),
                    )))
                }
                "regexFindIndex" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(self.result_type(
                        CType::Option(self.option_type(CType::Int)),
                        self.enum_ctype(parse_enum),
                    )))
                }
                "encodeHex" | "encodeBase64" | "encodeUrl" => Some(CType::Text),
                "regexReplace" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    Some(CType::Result(
                        self.result_type(CType::Text, self.enum_ctype(parse_enum)),
                    ))
                }
                "decodeUtf8" | "decodeHex" | "decodeBase64" | "decodeUrl" | "decodeUtf16"
                | "fromCodePoints" | "decodeHexBytes" | "decodeBase64Bytes" | "decodeUtf32"
                | "decodeUtf32Le" | "decodeUtf32Be" => {
                    let parse_enum = self.main_enums.get("ParseError").copied()?;
                    let ok_ty = match name {
                        "decodeHexBytes" | "decodeBase64Bytes" => CType::IntList,
                        _ => CType::Text,
                    };
                    Some(CType::Result(
                        self.result_type(ok_ty, self.enum_ctype(parse_enum)),
                    ))
                }
                _ => None,
            },
            "collections" => match name {
                "unique" | "reverse" | "sort" | "sortBy" | "intersperse" => args
                    .first()
                    .and_then(|a| self.expr_type_robust(&a.value))
                    .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok())),
                "flatten" => {
                    let list_ty = args
                        .first()
                        .and_then(|a| self.expr_type_robust(&a.value))
                        .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok()))?;
                    let (outer_elem, _, _, _) = self.list_info(list_ty)?;
                    let (inner_elem, _, _, _) = self.list_info(outer_elem)?;
                    Some(self.intern_list(inner_elem))
                }
                "binarySearch" => Some(CType::Option(self.option_type(CType::Int))),
                "groupBy" => {
                    let list_ty = args
                        .first()
                        .and_then(|a| self.expr_type_robust(&a.value))
                        .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok()))?;
                    let (elem, _, _, _) = self.list_info(list_ty)?;
                    let CType::Function(fid) = self.ty(&args.get(1)?.value).ok()? else {
                        return None;
                    };
                    let key = self.fn_type(fid).ret;
                    Some(CType::Map(self.intern_map(key, self.intern_list(elem))))
                }
                _ => None,
            },
            "core" => match name {
                "toText" | "typeName" => Some(CType::Text),
                "identity" => args
                    .first()
                    .and_then(|a| self.expr_type_robust(&a.value))
                    .or_else(|| args.first().and_then(|a| self.ty(&a.value).ok())),
                "compare" => Some(CType::Int),
                _ => None,
            },
            "io" => match name {
                "write" | "writeln" | "println" | "writeLine" | "eprint" | "eprintln" | "flush" => {
                    Some(CType::Unit)
                }
                "readLine" => Some(CType::Option(self.option_type(CType::Text))),
                "readAll" | "input" => Some(CType::Text),
                _ => None,
            },
            _ => self.std_call_result_type(namespace, name, args),
        }
    }

    fn call_std_text(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`std.text.{name}` argument {index}"), span)),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("`std.text.{name}` argument {index}"), span)),
            }
        };
        let parse_error_value =
            |message: &str| -> String { format!("m_rt_gen_parse_error({message})") };
        let result_helper =
            |this: &mut Self, ok_ty: CType, param: &str, body: String| -> Cg<String> {
                let Some(parse_enum) = this.main_enums.get("ParseError").copied() else {
                    return Err(this.unsupported("the `ParseError` type", span));
                };
                let id = this.result_type(ok_ty, this.enum_ctype(parse_enum));
                Ok(this.add_res_helper(id, param, &body.replace("@ID@", &id.to_string())))
            };
        match name {
            "trim" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!(
                    "m_rt_text_trim_end(m_rt_text_trim_start({t}))"
                )))
            }
            "toLower" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_text_to_lower({t})")))
            }
            "toUpper" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_text_to_upper({t})")))
            }
            "splitWhitespace" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_text_split_whitespace({t})")))
            }
            "chars" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_text_chars({t})")))
            }
            "lines" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_text_lines({t})")))
            }
            "bytes" | "encodeUtf8" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_encode_utf8({t})")))
            }
            "split" => {
                let t = text_arg(self, 0)?;
                let s = text_arg(self, 1)?;
                Ok(Some(format!("m_text_split({t}, {s})")))
            }
            "contains" | "startsWith" | "endsWith" => {
                let t = text_arg(self, 0)?;
                let n = text_arg(self, 1)?;
                let f = match name {
                    "contains" => "m_text_contains",
                    "startsWith" => "m_text_starts_with",
                    _ => "m_text_ends_with",
                };
                Ok(Some(format!("{f}({t}, {n})")))
            }
            "replace" => {
                let t = text_arg(self, 0)?;
                let f = text_arg(self, 1)?;
                let to = text_arg(self, 2)?;
                Ok(Some(format!("m_text_replace({t}, {f}, {to})")))
            }
            "repeat" => {
                let t = text_arg(self, 0)?;
                let n = int_arg(self, 1)?;
                Ok(Some(format!("m_rt_text_repeat({t}, {n})")))
            }
            "charAt" => {
                let t = text_arg(self, 0)?;
                let i = int_arg(self, 1)?;
                let opt = self.option_type(CType::Text);
                let helper=self.add_helper(format!("static mopt_{opt} @H@(MStr *text, int64_t index) {{\n    bool present = false;\n    MStr *out = m_rt_text_char_at(text, index, &present);\n    if (present) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(Some(format!("{helper}({t}, {i})")))
            }
            "join" => {
                let list = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::TextList)?,
                    None => return Err(self.unsupported("std.text.join without a list", span)),
                };
                let sep = text_arg(self, 1)?;
                let helper = self.add_helper("static MStr *@H@(MStrList list, MStr *separator) {\n    MBuf out = {0};\n    for (size_t i = 0; i < list.len; i++) {\n        if (i > 0) m_buf_push(&out, separator->data, separator->len);\n        m_buf_push(&out, list.items[i]->data, list.items[i]->len);\n    }\n    return m_buf_text(&out);\n}\n".into());
                Ok(Some(format!("{helper}({list}, {sep})")))
            }
            "decodeUtf8" => {
                let bytes = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => return Err(self.unsupported("std.text.decodeUtf8 without bytes", span)),
                };
                let h = result_helper(self, CType::Text, "MIntList bytes", "    bool ok = false;\n    MStr *out = m_rt_decode_utf8(bytes, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid UTF-8\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));".into())?;
                Ok(Some(format!("{h}({bytes})")))
            }
            "codePoints" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_code_points({t})")))
            }
            "fromCodePoints" => {
                let list = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => {
                        return Err(self.unsupported("std.text.fromCodePoints without values", span))
                    }
                };
                let h = result_helper(self, CType::Text, "MIntList values", "    bool ok = false;\n    MStr *out = m_rt_from_code_points(values, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid code point\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));".into())?;
                Ok(Some(format!("{h}({list})")))
            }
            "encodeHex" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_encode_hex({t})")))
            }
            "decodeHex" => {
                let t = text_arg(self, 0)?;
                let h = result_helper(self, CType::Text, "MStr *text", "    bool ok = false;\n    MStr *out = m_rt_decode_hex(text, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid hex\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));".into())?;
                Ok(Some(format!("{h}({t})")))
            }
            "encodeBase64" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_encode_base64({t})")))
            }
            "decodeBase64" => {
                let t = text_arg(self, 0)?;
                let h = result_helper(self, CType::Text, "MStr *text", "    bool ok = false;\n    MStr *out = m_rt_decode_base64(text, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid Base64\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));".into())?;
                Ok(Some(format!("{h}({t})")))
            }
            "encodeUrl" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_url_encode({t})")))
            }
            "decodeUrl" => {
                let t = text_arg(self, 0)?;
                let h = result_helper(self, CType::Text, "MStr *text", "    bool ok = false;\n    MStr *out = m_rt_url_decode(text, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    return m_res_@ID@_err(m_rt_gen_parse_error(m_text(\"invalid URL encoding\")));".into())?;
                Ok(Some(format!("{h}({t})")))
            }
            "encodeUtf16" | "decodeUtf16" => {
                if name == "encodeUtf16" {
                    let t = text_arg(self, 0)?;
                    Ok(Some(format!("m_rt_encode_utf16_bom({t})")))
                } else {
                    let bytes = match args.get(0) {
                        Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                        None => {
                            return Err(self.unsupported("std.text.decodeUtf16 without bytes", span))
                        }
                    };
                    let h = result_helper(self, CType::Text, "MIntList bytes", "    bool ok = false;\n    MStr *out = m_rt_decode_utf16_bom(bytes, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid UTF-16\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));".into())?;
                    Ok(Some(format!("{h}({bytes})")))
                }
            }
            "encodeHexBytes" | "encodeBase64Bytes" => {
                let bytes = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => {
                        return Err(
                            self.unsupported(&format!("std.text.{name} without bytes"), span)
                        )
                    }
                };
                let func = if name == "encodeHexBytes" {
                    "m_rt_encode_hex_bytes"
                } else {
                    "m_rt_encode_base64_bytes"
                };
                let h = result_helper(self, CType::Text, "MIntList bytes", format!("    bool ok = false;\n    MStr *out = {func}(bytes, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid bytes\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));"))?;
                Ok(Some(format!("{h}({bytes})")))
            }
            "decodeHexBytes" | "decodeBase64Bytes" => {
                let t = text_arg(self, 0)?;
                let func = if name == "decodeHexBytes" {
                    "m_rt_decode_hex_bytes"
                } else {
                    "m_rt_decode_base64_bytes"
                };
                let h = result_helper(self, CType::IntList, "MStr *text", format!("    bool ok = false;\n    MIntList out = {func}(text, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid encoded text\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));"))?;
                Ok(Some(format!("{h}({t})")))
            }
            "encodeUtf32Le" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_encode_utf32le({t})")))
            }
            "encodeUtf32Be" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_encode_utf32be({t})")))
            }
            "decodeUtf32Le" | "decodeUtf32Be" => {
                let units = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::IntList)?,
                    None => {
                        return Err(self.unsupported("std.text.decodeUtf32 without units", span))
                    }
                };
                let func = if name == "decodeUtf32Le" {
                    "m_rt_decode_utf32le"
                } else {
                    "m_rt_decode_utf32be"
                };
                let h = result_helper(self, CType::Text, "MIntList units", format!("    bool ok = false;\n    MStr *out = {func}(units, &ok);\n    if (ok) return m_res_@ID@_ok(out);\n    MStr *message = m_rt_error();\n    if (!message || message->len == 0) message = m_text(\"invalid UTF-32\");\n    return m_res_@ID@_err(m_rt_gen_parse_error(message));"))?;
                Ok(Some(format!("{h}({units})")))
            }
            "normalizeNfc" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_normalize_nfc({t})")))
            }
            "normalizeNfd" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_normalize_nfd({t})")))
            }
            "stripAccents" => {
                let t = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_strip_accents({t})")))
            }
            "isDigit" | "isLetter" | "isAlphabetic" | "isUppercase" | "isLowercase"
            | "isWhitespace" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("std.text character argument", span)),
                };
                let func = match name {
                    "isDigit" => "m_rt_is_digit",
                    "isLetter" => "m_rt_is_alpha",
                    "isAlphabetic" => "m_rt_is_alpha",
                    "isUppercase" => "m_rt_is_upper",
                    "isLowercase" => "m_rt_is_lower",
                    _ => "m_rt_is_space",
                };
                Ok(Some(format!("{func}((uint32_t)({value}))")))
            }
            "regexIsValid" => {
                let p = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_regex_text_is_valid({p})")))
            }
            "regexMatch" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::Bool, self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern", &format!("    bool ok = false;\n    bool matched = m_rt_regex_text_is_match(text, pattern, &ok);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    return m_res_{id}_ok(matched);"));
                Ok(Some(format!("{helper}({t}, {p})")))
            }
            "regexFind" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let opt = self.option_type(CType::Text);
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::Option(opt), self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern", &format!("    bool ok = false, found = false; MRxMatch match; memset(&match, 0, sizeof(match));\n    m_rt_regex_text_find(text, pattern, &ok, &found, &match);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    if (!found) return m_res_{id}_ok(m_opt_{opt}_none());\n    MStr *out = m_text_n(match.text->data, match.text->len);\n    m_rt_regex_match_free(&match);\n    return m_res_{id}_ok(m_opt_{opt}_some(out));"));
                Ok(Some(format!("{helper}({t}, {p})")))
            }
            "regexFindIndex" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let opt = self.option_type(CType::Int);
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::Option(opt), self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern", &format!("    bool ok = false, found = false; MRxMatch match; memset(&match, 0, sizeof(match));\n    m_rt_regex_text_find(text, pattern, &ok, &found, &match);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    if (!found) return m_res_{id}_ok(m_opt_{opt}_none());\n    int64_t index = (int64_t)match.start;\n    m_rt_regex_match_free(&match);\n    return m_res_{id}_ok(m_opt_{opt}_some(index));"));
                Ok(Some(format!("{helper}({t}, {p})")))
            }
            "regexFindAll" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::TextList, self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern", &format!("    bool ok = false;\n    MStrList out = m_rt_regex_text_find_all(text, pattern, &ok);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    return m_res_{id}_ok(out);"));
                Ok(Some(format!("{helper}({t}, {p})")))
            }
            "regexSplit" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::TextList, self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern", &format!("    bool ok = false;\n    MStrList out = m_rt_regex_text_split(text, pattern, &ok);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    return m_res_{id}_ok(out);"));
                Ok(Some(format!("{helper}({t}, {p})")))
            }
            "regexReplace" => {
                let t = text_arg(self, 0)?;
                let p = text_arg(self, 1)?;
                let r = text_arg(self, 2)?;
                let parse_enum = self.main_enums.get("ParseError").copied().unwrap();
                let id = self.result_type(CType::Text, self.enum_ctype(parse_enum));
                let helper = self.add_res_helper(id, "MStr *text, MStr *pattern, MStr *replacement", &format!("    bool ok = false;\n    MStr *out = m_rt_regex_text_replace(text, pattern, replacement, &ok);\n    if (!ok) {{ MStr *m = m_rt_error(); return m_res_{id}_err(m_rt_gen_parse_error(m && m->len ? m : m_text(\"invalid regular expression\"))); }}\n    return m_res_{id}_ok(out);"));
                Ok(Some(format!("{helper}({t}, {p}, {r})")))
            }
            _ => Ok(None),
        }
    }

    fn call_std_collections(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let need = |this: &Self, count: usize| -> Cg<()> {
            if args.len() != count {
                return Err(this.unsupported(
                    &format!("`std.collections.{name}` with {} argument(s)", args.len()),
                    span,
                ));
            }
            Ok(())
        };
        let first_list = |this: &mut Self| -> Cg<(CType, CType, String, String, String, String)> {
            let Some(arg) = args.get(0) else {
                return Err(this.unsupported(&format!("`std.collections.{name}` argument 0"), span));
            };
            let list_ty = this.ty(&arg.value)?;
            let Some((element, prefix, c_name, _)) = this.list_info(list_ty) else {
                return Err(
                    this.unsupported(&format!("`std.collections.{name}` needs a list"), span)
                );
            };
            let code = this.expr(&arg.value)?;
            let elem_c = this.c_type_name(element);
            Ok((list_ty, element, prefix, c_name, code, elem_c))
        };
        match name {
            "zip" | "enumerate" => {
                need(self, if name == "zip" { 2 } else { 1 })?;
                let (_, element, _, c_name, recv, _) = first_list(self)?;
                let Some(result_ty) = self
                    .types
                    .get(&span.start)
                    .cloned()
                    .and_then(|ty| self.c_type_from_ty(&ty, span).ok())
                else {
                    return Err(self
                        .unsupported(&format!("the `std.collections.{name}` result type"), span));
                };
                let Some((tuple_ty, out_prefix, out_name, _)) = self.list_info(result_ty) else {
                    return Err(self
                        .unsupported(&format!("the `std.collections.{name}` result type"), span));
                };
                let CType::Struct(ti) = tuple_ty else {
                    return Err(self.unsupported(
                        &format!("the `std.collections.{name}` tuple element"),
                        span,
                    ));
                };
                let fields = self.structs[ti].fields.clone();
                if fields.len() != 2 {
                    return Err(self
                        .unsupported(&format!("the `std.collections.{name}` tuple arity"), span));
                }
                let (f0_name, f0_ty) = fields[0].clone();
                let (f1_name, f1_ty) = fields[1].clone();
                let tuple_c = self.c_type_name(tuple_ty);
                let (helper, call) = if name == "zip" {
                    let Some(second) = args.get(1) else {
                        return Err(self.unsupported("`std.collections.zip` argument 1", span));
                    };
                    let second_ty = self.ty(&second.value)?;
                    let Some((second_elem, _, second_name, _)) = self.list_info(second_ty) else {
                        return Err(self.unsupported("`std.collections.zip` needs a list", span));
                    };
                    let other = self.expr(&second.value)?;
                    let left_value = self.convert_code("a.items[i]", element, f0_ty)?;
                    let right_value = self.convert_code("b.items[i]", second_elem, f1_ty)?;
                    let helper = self.add_helper(format!(
                        "static {out_name} @H@({c_name} a, {second_name} b) {{\n    {out_name} out = {out_prefix}_empty();\n    size_t n = a.len < b.len ? a.len : b.len;\n    for (size_t i = 0; i < n; i++) {{\n        {tuple_c} item; memset(&item, 0, sizeof(item));\n        item.{f0_name} = {left_value};\n        item.{f1_name} = {right_value};\n        {out_prefix}_push(&out, item);\n    }}\n    return out;\n}}\n"
                    ));
                    (helper, format!("({recv}, {other})"))
                } else {
                    let index_value = self.convert_code("(int64_t)i", CType::Int, f0_ty)?;
                    let item_value = self.convert_code("list.items[i]", element, f1_ty)?;
                    let helper = self.add_helper(format!(
                        "static {out_name} @H@({c_name} list) {{\n    {out_name} out = {out_prefix}_empty();\n    for (size_t i = 0; i < list.len; i++) {{\n        {tuple_c} item; memset(&item, 0, sizeof(item));\n        item.{f0_name} = {index_value};\n        item.{f1_name} = {item_value};\n        {out_prefix}_push(&out, item);\n    }}\n    return out;\n}}\n"
                    ));
                    (helper, format!("({recv})"))
                };
                Ok(Some(format!("{helper}{call}")))
            }
            "flatten" => {
                need(self, 1)?;
                let (_, element, _, c_name, recv, _) = first_list(self)?;
                let Some((inner_elem, _, inner_name, _)) = self.list_info(element) else {
                    return Err(
                        self.unsupported("`std.collections.flatten` needs a list of lists", span)
                    );
                };
                let out_ty = self.intern_list(inner_elem);
                let Some((_, out_prefix, out_name, _)) = self.list_info(out_ty) else {
                    return Err(self.unsupported("the `std.collections.flatten` result type", span));
                };
                let helper = self.add_helper(format!(
                    "static {out_name} @H@({c_name} list) {{\n    {out_name} out = {out_prefix}_empty();\n    for (size_t i = 0; i < list.len; i++) {{\n        {inner_name} inner = list.items[i];\n        for (size_t j = 0; j < inner.len; j++) {out_prefix}_push(&out, inner.items[j]);\n    }}\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv})")))
            }
            "unique" => {
                need(self, 1)?;
                let (_, element, prefix, c_name, recv, elem_c) = first_list(self)?;
                let eq = self.eq_code(element, "out.items[j]", "item");
                let helper = self.add_helper(format!(
                    "static {c_name} @H@({c_name} list) {{\n    {c_name} out = {prefix}_empty();\n    for (size_t i = 0; i < list.len; i++) {{\n        {elem_c} item = list.items[i];\n        bool seen = false;\n        for (size_t j = 0; j < out.len; j++) {{ if ({eq}) {{ seen = true; break; }} }}\n        if (!seen) {prefix}_push(&out, item);\n    }}\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv})")))
            }
            "groupBy" => {
                need(self, 2)?;
                let (_, element, _, c_name, recv, elem_c) = first_list(self)?;
                let CType::Function(fid) = self.ty(&args[1].value)? else {
                    return Err(self.unsupported("`std.collections.groupBy` callback", span));
                };
                let key_ty = self.fn_type(fid).ret;
                let key_c = self.c_type_name(key_ty);
                let value_ty = self.intern_list(element);
                let Some((_, list_prefix, list_c, _)) = self.list_info(value_ty) else {
                    return Err(self.unsupported("`std.collections.groupBy` value", span));
                };
                let map_id = self.intern_map(key_ty, value_ty);
                let ctor = self.map_ctor_helper(map_id)?;
                let closure = self.closure_arg(&args[1], span)?;
                let helper = self.add_helper(format!(
                    "static mmap_{map_id} *@H@({c_name} list, MClosure function) {{\n    {key_c} (*keyfn)(void *, {elem_c}) = ({key_c} (*)(void *, {elem_c}))function.invoke;\n    mmap_{map_id} *out = {ctor}();\n    for (size_t i = 0; i < list.len; i++) {{\n        {key_c} key = keyfn(function.env, list.items[i]);\n        {list_c} bucket; memset(&bucket, 0, sizeof(bucket));\n        if (!m_rt_map_get(out, &key, &bucket)) bucket = {list_prefix}_empty();\n        {list_prefix}_push(&bucket, list.items[i]);\n        m_rt_map_set(out, &key, &bucket);\n    }}\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv}, {closure})")))
            }
            "partition" => {
                need(self, 2)?;
                let (_, element, _, c_name, recv, elem_c) = first_list(self)?;
                let Some(result_ty) = self
                    .types
                    .get(&span.start)
                    .cloned()
                    .and_then(|ty| self.c_type_from_ty(&ty, span).ok())
                else {
                    return Err(
                        self.unsupported("the `std.collections.partition` result type", span)
                    );
                };
                let CType::Struct(ti) = result_ty else {
                    return Err(
                        self.unsupported("the `std.collections.partition` result type", span)
                    );
                };
                let fields = self.structs[ti].fields.clone();
                if fields.len() != 2 {
                    return Err(
                        self.unsupported("the `std.collections.partition` tuple arity", span)
                    );
                }
                let (f0_name, f0_ty) = fields[0].clone();
                let (f1_name, f1_ty) = fields[1].clone();
                let Some((_, left_prefix, left_c, _)) = self.list_info(f0_ty) else {
                    return Err(self.unsupported("the `std.collections.partition` left type", span));
                };
                let Some((_, right_prefix, right_c, _)) = self.list_info(f1_ty) else {
                    return Err(
                        self.unsupported("the `std.collections.partition` right type", span)
                    );
                };
                let tuple_c = self.c_type_name(result_ty);
                let closure = self.closure_arg(&args[1], span)?;
                let helper = self.add_helper(format!(
                    "static {tuple_c} @H@({c_name} list, MClosure function) {{\n    {tuple_c} out; memset(&out, 0, sizeof(out));\n    {left_c} left = {left_prefix}_empty();\n    {right_c} right = {right_prefix}_empty();\n    bool (*fn)(void *, {elem_c}) = (bool (*)(void *, {elem_c}))function.invoke;\n    for (size_t i = 0; i < list.len; i++) {{\n        if (fn(function.env, list.items[i])) {left_prefix}_push(&left, list.items[i]);\n        else {right_prefix}_push(&right, list.items[i]);\n    }}\n    out.{f0_name} = left;\n    out.{f1_name} = right;\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv}, {closure})")))
            }
            "binarySearch" => {
                need(self, 2)?;
                let (_, element, _, c_name, recv, elem_c) = first_list(self)?;
                if !self.orderable(element) {
                    return Err(
                        self.unsupported("`std.collections.binarySearch` element type", span)
                    );
                }
                let needle = self.coerce_expr(&args[1].value, element)?;
                let greater = self.order_gt(element, "needle", "list.items[mid]");
                let less = self.order_gt(element, "list.items[mid]", "needle");
                let opt = self.option_type(CType::Int);
                let helper = self.add_helper(format!(
                    "static mopt_{opt} @H@({c_name} list, {elem_c} needle) {{\n    size_t low = 0, high = list.len;\n    bool found = false; int64_t index = 0;\n    while (low < high) {{\n        size_t mid = low + (high - low) / 2;\n        if ({greater}) high = mid;\n        else if ({less}) low = mid + 1;\n        else {{ index = (int64_t)mid; found = true; break; }}\n    }}\n    if (found) return m_opt_{opt}_some(index);\n    return m_opt_{opt}_none();\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv}, {needle})")))
            }
            "sort" | "reverse" => {
                need(self, 1)?;
                let (_, element, prefix, _, recv, _) = first_list(self)?;
                if name == "sort" && !self.orderable(element) {
                    return Err(self.unsupported("`std.collections.sort` element type", span));
                }
                let func = if name == "sort" {
                    format!("{prefix}_sorted")
                } else {
                    format!("{prefix}_reversed")
                };
                Ok(Some(format!("{func}({recv})")))
            }
            "sortBy" => {
                need(self, 2)?;
                let (_, element, prefix, c_name, recv, elem_c) = first_list(self)?;
                let CType::Function(fid) = self.ty(&args[1].value)? else {
                    return Err(self.unsupported("`std.collections.sortBy` callback", span));
                };
                let key_ty = self.fn_type(fid).ret;
                if !self.orderable(key_ty) {
                    return Err(self.unsupported("`std.collections.sortBy` key type", span));
                }
                let key_c = self.c_type_name(key_ty);
                let compare = self.order_gt(key_ty, "previous_key", "current_key");
                let closure = self.closure_arg(&args[1], span)?;
                let helper = self.add_helper(format!(
                    "static {c_name} @H@({c_name} list, MClosure function) {{\n    {c_name} out = {prefix}_slice(list, 0, list.len);\n    {key_c} (*key)(void *, {elem_c}) = ({key_c} (*)(void *, {elem_c}))function.invoke;\n    for (size_t i = 1; i < out.len; i++) {{\n        {elem_c} current = out.items[i];\n        {key_c} current_key = key(function.env, current);\n        size_t j = i;\n        while (j > 0) {{\n            {elem_c} previous = out.items[j - 1];\n            {key_c} previous_key = key(function.env, previous);\n            if (!({compare})) break;\n            out.items[j] = previous;\n            j--;\n        }}\n        out.items[j] = current;\n    }}\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv}, {closure})")))
            }
            "intersperse" => {
                need(self, 2)?;
                let (_, element, prefix, c_name, recv, elem_c) = first_list(self)?;
                let separator = self.coerce_expr(&args[1].value, element)?;
                let helper = self.add_helper(format!(
                    "static {c_name} @H@({c_name} list, {elem_c} separator) {{\n    {c_name} out = {prefix}_empty();\n    for (size_t i = 0; i < list.len; i++) {{\n        if (i > 0) {prefix}_push(&out, separator);\n        {prefix}_push(&out, list.items[i]);\n    }}\n    return out;\n}}\n"
                ));
                Ok(Some(format!("{helper}({recv}, {separator})")))
            }
            _ => Ok(None),
        }
    }

    fn call_std_namespace(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        let text_arg =
            |this: &mut Self, index: usize| -> Cg<String> {
                match args.get(index) {
                    Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                    None => Err(this
                        .unsupported(&format!("`std.{namespace}.{name}` argument {index}"), span)),
                }
            };
        let int_arg =
            |this: &mut Self, index: usize| -> Cg<String> {
                match args.get(index) {
                    Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                    None => Err(this
                        .unsupported(&format!("`std.{namespace}.{name}` argument {index}"), span)),
                }
            };
        match namespace {
            "core" => match name {
                "identity" => {
                    let Some(arg) = args.first() else {
                        return Err(self.unsupported("`std.core.identity` argument", span));
                    };
                    Ok(Some(self.expr(&arg.value)?))
                }
                "toText" => {
                    let Some(arg) = args.first() else {
                        return Err(self.unsupported("`std.core.toText` argument", span));
                    };
                    let ty = self
                        .expr_type_robust(&arg.value)
                        .or_else(|| self.ty(&arg.value).ok())
                        .unwrap_or(CType::Int);
                    let code = self.expr(&arg.value)?;
                    self.format_expr(ty, &code)
                        .map(Some)
                        .ok_or_else(|| self.unsupported("`std.core.toText` argument type", span))
                }
                "typeName" => {
                    let Some(arg) = args.first() else {
                        return Err(self.unsupported("`std.core.typeName` argument", span));
                    };
                    let ty = self
                        .expr_type_robust(&arg.value)
                        .or_else(|| self.ty(&arg.value).ok())
                        .unwrap_or(CType::Int);
                    Ok(Some(format!(
                        "m_text({})",
                        c_string_literal(&self.type_label(ty))
                    )))
                }
                "compare" => {
                    let (Some(first), Some(second)) = (args.first(), args.get(1)) else {
                        return Err(self.unsupported("`std.core.compare` arguments", span));
                    };
                    let ty = self
                        .expr_type_robust(&first.value)
                        .or_else(|| self.ty(&first.value).ok())
                        .unwrap_or(CType::Int);
                    let left = self.expr(&first.value)?;
                    let right = self.coerce_expr(&second.value, ty)?;
                    let greater = self.order_gt(ty, &left, &right);
                    let less = self.order_gt(ty, &right, &left);
                    Ok(Some(format!("({less} ? -1 : ({greater} ? 1 : 0))")))
                }
                _ => Ok(None),
            },
            "fs" => match name {
                "join" | "resolve" => {
                    let left = text_arg(self, 0)?;
                    let right = text_arg(self, 1)?;
                    let func = if name == "join" {
                        "m_rt_path_join"
                    } else {
                        "m_rt_path_resolve"
                    };
                    Ok(Some(format!("{func}({left}, {right})")))
                }
                "separator" => Ok(Some("m_rt_path_separator()".into())),
                "isAbsolute" => {
                    let path = text_arg(self, 0)?;
                    Ok(Some(format!("m_rt_path_is_absolute({path})")))
                }
                "normalize" => {
                    let path = text_arg(self, 0)?;
                    Ok(Some(format!("m_rt_path_normalize({path})")))
                }
                "components" => {
                    let path = text_arg(self, 0)?;
                    Ok(Some(format!("m_rt_path_components({path})")))
                }
                "parent" | "fileName" | "fileStem" | "extension" => {
                    let path = text_arg(self, 0)?;
                    let func = match name {
                        "parent" => "m_rt_path_parent",
                        "fileName" => "m_rt_path_file_name",
                        "fileStem" => "m_rt_path_file_stem",
                        _ => "m_rt_path_extension",
                    };
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MStr *path) {{\n    MStr *out = NULL;\n    if ({func}(path, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(Some(format!("{helper}({path})")))
                }
                _ => Ok(None),
            },
            "sys" => match name {
                "osName" => Ok(Some("m_rt_sys_os_name()".into())),
                "arch" => Ok(Some("m_rt_sys_arch()".into())),
                "family" => Ok(Some("m_rt_sys_family()".into())),
                "pathSeparator" => Ok(Some("m_rt_sys_path_separator()".into())),
                "lineSeparator" => Ok(Some("m_rt_sys_line_separator()".into())),
                "cpuCount" => Ok(Some("m_rt_sys_cpu_count()".into())),
                "tempDir" => Ok(Some("m_rt_sys_temp_dir()".into())),
                "env" => {
                    let key = text_arg(self, 0)?;
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MStr *name) {{\n    MStr *out = NULL;\n    if (m_rt_sys_env_get(name, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(Some(format!("{helper}({key})")))
                }
                _ => Ok(None),
            },
            "time" => match name {
                "formatIso" => {
                    let millis = int_arg(self, 0)?;
                    Ok(Some(format!(
                        "m_rt_datetime_format_iso(m_rt_datetime_from_millis({millis}))"
                    )))
                }
                "formatDuration" => {
                    let millis = int_arg(self, 0)?;
                    Ok(Some(format!("m_rt_format_duration({millis})")))
                }
                "year" | "month" | "day" | "hour" | "minute" | "second" | "millisecond"
                | "weekday" | "dayOfYear" => {
                    let millis = int_arg(self, 0)?;
                    Ok(Some(format!("m_rt_time_part({millis}, \"{name}\")")))
                }
                "startOfDay" => {
                    let millis = int_arg(self, 0)?;
                    Ok(Some(format!("m_rt_start_of_day({millis})")))
                }
                "isLeapYear" => {
                    let year = int_arg(self, 0)?;
                    Ok(Some(format!("m_rt_is_leap_year({year})")))
                }
                "daysInMonth" => {
                    let year = int_arg(self, 0)?;
                    let month = int_arg(self, 1)?;
                    Ok(Some(format!("m_rt_days_in_month({year}, {month})")))
                }
                "parseIso" => {
                    let text = text_arg(self, 0)?;
                    let Some(parse_enum) = self.main_enums.get("ParseError").copied() else {
                        return Ok(None);
                    };
                    let id = self.result_type(CType::Int, self.enum_ctype(parse_enum));
                    let helper = self.add_res_helper(id, "MStr *text", &format!("    MDateTime dt; MStr *message = NULL;\n    if (m_rt_datetime_parse_ex(text, false, &dt, &message)) return m_res_{id}_ok(dt.millis);\n    return m_res_{id}_err(m_rt_gen_parse_error(message ? message : m_text(\"invalid date\")));"));
                    Ok(Some(format!("{helper}({text})")))
                }
                "fromParts" => {
                    let mut values = Vec::new();
                    for i in 0..6 {
                        values.push(int_arg(self, i)?);
                    }
                    let Some(parse_enum) = self.main_enums.get("ParseError").copied() else {
                        return Ok(None);
                    };
                    let id = self.result_type(CType::Int, self.enum_ctype(parse_enum));
                    let helper = self.add_res_helper(id, "int64_t year, int64_t month, int64_t day, int64_t hour, int64_t minute, int64_t second", &format!("    int64_t out = 0; MStr *message = NULL;\n    if (m_rt_time_from_parts(year, month, day, hour, minute, second, &out, &message)) return m_res_{id}_ok(out);\n    return m_res_{id}_err(m_rt_gen_parse_error(message ? message : m_text(\"invalid date\")));"));
                    Ok(Some(format!("{helper}({})", values.join(", "))))
                }
                _ => Ok(None),
            },
            "text" => self.call_std_text(name, args, span),
            "io" => match name {
                "write" | "writeln" | "println" | "writeLine" | "eprint" | "eprintln" => {
                    if args.len() != 1 {
                        return Err(self
                            .unsupported(&format!("`std.io.{name}` without one argument"), span));
                    }
                    let value = self.expr(&args[0].value)?;
                    let ty = self.ty(&args[0].value)?;
                    let Some(formatted) = self.format_expr(ty, &value) else {
                        return Err(
                            self.unsupported("writing this value type in the native backend", span)
                        );
                    };
                    let newline = name != "write" && name != "eprint";
                    let is_err = name.starts_with('e');
                    let function = match (is_err, newline) {
                        (false, false) => "m_rt_stdout_write",
                        (false, true) => "m_rt_stdout_writeln",
                        (true, false) => "m_rt_stderr_write",
                        (true, true) => "m_rt_stderr_writeln",
                    };
                    Ok(Some(format!("{function}({formatted})")))
                }
                "readLine" => {
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{\n    bool present = false;\n    MStr *line = m_rt_io_read_line(&present);\n    if (present) return m_opt_{opt}_some(line);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(Some(format!("{helper}()")))
                }
                "readAll" => Ok(Some("m_rt_io_read_all()".into())),
                "flush" => Ok(Some("m_rt_stdout_flush()".into())),
                _ => Ok(None),
            },
            "cli" => self.call_std_cli(name, args, span),
            "collections" => self.call_std_collections(name, args, span),
            _ => self.call_std_ext(namespace, name, args, span),
        }
    }

    fn call_user(&mut self, path: &[String], args: &[Arg], expr: &Expr) -> Cg<String> {
        let label = path.join(".");
        if path.len() == 1 {
            if let Some(local) = self.lookup(&path[0]).cloned() {
                if let CType::Function(id) = local.ty {
                    return self.call_closure_value(&local.c_name, id, args, expr);
                }
            }
            if let Some((decl, module)) = self.generic_functions.get(&path[0]).cloned() {
                return self.call_generic_function(&decl, module, &[], args, expr.span);
            }
        }
        let Some(signature) = self.resolve_function(path) else {
            return Err(Diagnostic::error(
                "N001",
                format!("the native backend cannot call `{label}`"),
                expr.span,
            )
            .with_note("built-ins outside this tier need `morrow build --fused`"));
        };
        let values = self.prepare_call_args(
            &label,
            &signature.params,
            &signature.defaults,
            signature.variadic,
            &signature.param_names,
            args,
            expr.span,
        )?;
        Ok(format!("{}({})", signature.c_name, values.join(", ")))
    }

    fn call_closure_value(
        &mut self,
        closure: &str,
        id: usize,
        args: &[Arg],
        expr: &Expr,
    ) -> Cg<String> {
        let signature = self.fn_type(id);
        if args.len() != signature.params.len() {
            return Err(Diagnostic::error(
                "N001",
                format!(
                    "function value takes {} argument(s), found {}",
                    signature.params.len(),
                    args.len()
                ),
                expr.span,
            ));
        }
        let mut values = Vec::new();
        for (arg, expected) in args.iter().zip(&signature.params) {
            if arg.name.is_some() {
                return Err(
                    self.unsupported("named arguments in the native backend", arg.value.span)
                );
            }
            let code = self.coerce_expr(&arg.value, *expected)?;
            values.push(code);
        }
        let mut param_types = vec!["void *".to_string()];
        param_types.extend(signature.params.iter().map(|ty| self.c_type_name(*ty)));
        let mut call_args = vec![format!("({closure}).env")];
        call_args.extend(values);
        Ok(format!(
            "(({} (*)({}))({closure}).invoke)({})",
            self.c_type_name(signature.ret),
            param_types.join(", "),
            call_args.join(", ")
        ))
    }

    fn as_text(&mut self, expr: &Expr) -> Cg<String> {
        let code = self.expr(expr)?;
        let ty = self.ty(expr)?;
        match self.format_expr(ty, &code) {
            Some(text) => Ok(text),
            None => Err(self.unsupported("this value as text", expr.span)),
        }
    }

    fn binary_from_codes(
        &mut self,
        op: AssignOp,
        left: &str,
        right: &str,
        ty: CType,
        span: Span,
    ) -> Cg<String> {
        Ok(match (op, ty) {
            (AssignOp::Add, CType::Int) => format!("m_add_int({left}, {right})"),
            (AssignOp::Sub, CType::Int) => format!("m_sub_int({left}, {right})"),
            (AssignOp::Mul, CType::Int) => format!("m_mul_int({left}, {right})"),
            (AssignOp::Div, CType::Int) => format!("m_div_int({left}, {right})"),
            (AssignOp::Rem, CType::Int) => format!("m_rem_int({left}, {right})"),
            (AssignOp::Add, CType::Text) => format!("m_concat({left}, {right})"),
            (AssignOp::Add, CType::Float) => format!("({left} + {right})"),
            (AssignOp::Sub, CType::Float) => format!("({left} - {right})"),
            (AssignOp::Mul, CType::Float) => format!("({left} * {right})"),
            (AssignOp::Div, CType::Float) => format!("({left} / {right})"),
            _ => return Err(self.unsupported("this compound assignment", span)),
        })
    }

    fn binary(&mut self, op: BinOp, left: &Expr, right: &Expr, span: Span) -> Cg<String> {
        let mut left_code = self.expr(left)?;
        let mut left_ty = self.ty(left)?;
        let mut right_code;
        let mut right_ty;
        if op == BinOp::Coalesce {
            if let CType::Option(id) = left_ty {
                let inner = self.option_types.borrow()[id];
                if let ExprKind::Throw(throw_value) = &right.kind {
                    self.counter += 1;
                    let temp = format!("mv_coal_{}", self.counter);
                    self.line(&format!("mopt_{id} {temp}_opt = {left_code};"));
                    if inner == CType::Unit {
                        self.line(&format!("int {temp}_res = 0;"));
                    } else {
                        let default = self.default_code(inner)?;
                        self.line(&format!(
                            "{} {temp}_res = {default};",
                            self.c_type_name(inner)
                        ));
                    }
                    self.line(&format!("if ({temp}_opt.present) {{"));
                    self.indent += 1;
                    if inner != CType::Unit {
                        self.line(&format!("{temp}_res = *{temp}_opt.value;"));
                    }
                    self.indent -= 1;
                    self.line("} else {");
                    self.indent += 1;
                    let err_ty = self.ty(throw_value)?;
                    let err_code = self.expr(throw_value)?;
                    let raise = self.raise_statement(err_ty, &err_code);
                    self.line(&raise);
                    self.indent -= 1;
                    self.line("}");
                    if inner == CType::Unit {
                        return Ok("0".to_string());
                    }
                    return Ok(format!("{temp}_res"));
                }
                right_code = self.expr(right)?;
                right_ty = self.ty(right)?;
                let fallback = self.coerce_expr(right, inner)?;
                return Ok(format!("m_opt_{id}_or({left_code}, {fallback})"));
            }
            return Err(self.unsupported("`??` on this value in the native backend", span));
        }
        right_code = self.expr(right)?;
        right_ty = self.ty(right)?;
        let collection_ctor = |e: &Expr| -> bool {
            if let ExprKind::Call { callee, .. } = &e.kind {
                if let Some(path) = callee_path(callee) {
                    return path.len() == 2
                        && matches!(
                            path[0].as_str(),
                            "Map" | "Set" | "Queue" | "Stack" | "Deque" | "Iterator" | "List"
                        )
                        && (path[1] == "new" || path[1] == "of");
                }
            }
            false
        };
        if left_ty != right_ty
            && matches!(
                right_ty,
                CType::Set(_)
                    | CType::Map(_)
                    | CType::Queue(_)
                    | CType::Stack(_)
                    | CType::Deque(_)
                    | CType::Iterator(_)
                    | CType::TextList
                    | CType::IntList
                    | CType::StructList(_)
                    | CType::List(_)
            )
            && collection_ctor(left)
        {
            left_ty = right_ty;
        } else if left_ty != right_ty
            && matches!(
                left_ty,
                CType::Set(_)
                    | CType::Map(_)
                    | CType::Queue(_)
                    | CType::Stack(_)
                    | CType::Deque(_)
                    | CType::Iterator(_)
                    | CType::TextList
                    | CType::IntList
                    | CType::StructList(_)
                    | CType::List(_)
            )
            && collection_ctor(right)
        {
            right_ty = left_ty;
        }
        if left_ty != right_ty {
            let (new_left, new_right, new_ty) = match (left_ty, right_ty) {
                (CType::Number, other)
                    if matches!(other, CType::Int | CType::Float | CType::Number) =>
                {
                    let converted = self.convert_code(&right_code, right_ty, CType::Number)?;
                    (left_code.clone(), converted, CType::Number)
                }
                (other, CType::Number)
                    if matches!(other, CType::Int | CType::Float | CType::Number) =>
                {
                    let converted = self.convert_code(&left_code, left_ty, CType::Number)?;
                    (converted, right_code.clone(), CType::Number)
                }
                (CType::Int, CType::Float) => {
                    let converted = self.convert_code(&left_code, left_ty, CType::Float)?;
                    (converted, right_code.clone(), CType::Float)
                }
                (CType::Float, CType::Int) => {
                    let converted = self.convert_code(&right_code, right_ty, CType::Float)?;
                    (left_code.clone(), converted, CType::Float)
                }
                (CType::Set(a), CType::Set(b)) if self.elem_types.borrow()[a] == self.elem_types.borrow()[b] => {
                    (left_code.clone(), right_code.clone(), left_ty)
                }
                (CType::Map(a), CType::Map(b)) if self.map_types.borrow()[a] == self.map_types.borrow()[b] => {
                    (left_code.clone(), right_code.clone(), left_ty)
                }
                (CType::Queue(a), CType::Queue(b)) | (CType::Stack(a), CType::Stack(b)) | (CType::Deque(a), CType::Deque(b))
                    if self.elem_types.borrow()[a] == self.elem_types.borrow()[b] => {
                    (left_code.clone(), right_code.clone(), left_ty)
                }
                _ => {
                    return Err(self.unsupported(
                        "mixed operand types in the native backend (Morrow has no implicit numeric conversion)",
                        span,
                    ))
                }
            };
            left_code = new_left;
            right_code = new_right;
            left_ty = new_ty;
            right_ty = new_ty;
        }
        let ty = left_ty;
        if matches!(ty, CType::Struct(_)) && !matches!(op, BinOp::Eq | BinOp::NotEq) {
            return Err(self.unsupported("this operator on a record", span));
        }
        let result = match (op, ty) {
            (BinOp::Add, CType::Int) => format!("m_add_int({left_code}, {right_code})"),
            (BinOp::Sub, CType::Int) => format!("m_sub_int({left_code}, {right_code})"),
            (BinOp::Mul, CType::Int) => format!("m_mul_int({left_code}, {right_code})"),
            (BinOp::Div, CType::Int) => format!("m_div_int({left_code}, {right_code})"),
            (BinOp::Rem, CType::Int) => format!("m_rem_int({left_code}, {right_code})"),
            (BinOp::Add, CType::Float) => format!("({left_code} + {right_code})"),
            (BinOp::Sub, CType::Float) => format!("({left_code} - {right_code})"),
            (BinOp::Mul, CType::Float) => format!("({left_code} * {right_code})"),
            (BinOp::Div, CType::Float) => format!("({left_code} / {right_code})"),
            (BinOp::Rem, CType::Float) => format!("fmod({left_code}, {right_code})"),
            (BinOp::Add, CType::Number) => format!("m_num_add({left_code}, {right_code})"),
            (BinOp::Sub, CType::Number) => format!("m_num_sub({left_code}, {right_code})"),
            (BinOp::Mul, CType::Number) => format!("m_num_mul({left_code}, {right_code})"),
            (BinOp::Div, CType::Number) => format!("m_num_div({left_code}, {right_code})"),
            (BinOp::Rem, CType::Number) => format!("m_num_rem({left_code}, {right_code})"),
            (BinOp::Add, CType::Text) => format!("m_concat({left_code}, {right_code})"),
            (BinOp::Eq, CType::Text) => format!("m_text_eq({left_code}, {right_code})"),
            (BinOp::NotEq, CType::Text) => format!("(!m_text_eq({left_code}, {right_code}))"),
            (BinOp::Lt, CType::Text) => format!("m_text_lt({left_code}, {right_code})"),
            (BinOp::LtEq, CType::Text) => format!("(!m_text_lt({right_code}, {left_code}))"),
            (BinOp::Gt, CType::Text) => format!("m_text_lt({right_code}, {left_code})"),
            (BinOp::GtEq, CType::Text) => format!("(!m_text_lt({left_code}, {right_code}))"),
            (BinOp::Eq, CType::Number) => format!("m_num_eq({left_code}, {right_code})"),
            (BinOp::NotEq, CType::Number) => format!("(!m_num_eq({left_code}, {right_code}))"),
            (BinOp::Lt, CType::Number) => format!("m_num_cmp({left_code}, {right_code}) < 0"),
            (BinOp::LtEq, CType::Number) => format!("m_num_cmp({left_code}, {right_code}) <= 0"),
            (BinOp::Gt, CType::Number) => format!("m_num_cmp({left_code}, {right_code}) > 0"),
            (BinOp::GtEq, CType::Number) => format!("m_num_cmp({left_code}, {right_code}) >= 0"),
            (BinOp::Eq, CType::Enum(_)) => format!("({left_code} == {right_code})"),
            (BinOp::NotEq, CType::Enum(_)) => format!("({left_code} != {right_code})"),
            (BinOp::Eq, CType::Option(_)) => self.eq_code(ty, &left_code, &right_code),
            (BinOp::NotEq, CType::Option(_)) => {
                format!("(!{})", self.eq_code(ty, &left_code, &right_code))
            }
            (BinOp::Eq, CType::Struct(_)) => self.eq_code(ty, &left_code, &right_code),
            (BinOp::NotEq, CType::Struct(_)) => {
                format!("(!{})", self.eq_code(ty, &left_code, &right_code))
            }
            (
                BinOp::Eq,
                CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_),
            ) => self.eq_code(ty, &left_code, &right_code),
            (
                BinOp::NotEq,
                CType::TextList | CType::IntList | CType::StructList(_) | CType::List(_),
            ) => {
                format!("(!{})", self.eq_code(ty, &left_code, &right_code))
            }
            (
                BinOp::Eq,
                CType::Set(_)
                | CType::Map(_)
                | CType::Queue(_)
                | CType::Stack(_)
                | CType::Deque(_)
                | CType::Result(_)
                | CType::PayloadEnum(_)
                | CType::DateTime
                | CType::Json,
            ) => self.eq_code(ty, &left_code, &right_code),
            (
                BinOp::NotEq,
                CType::Set(_)
                | CType::Map(_)
                | CType::Queue(_)
                | CType::Stack(_)
                | CType::Deque(_)
                | CType::Result(_)
                | CType::PayloadEnum(_)
                | CType::DateTime
                | CType::Json,
            ) => format!("(!{})", self.eq_code(ty, &left_code, &right_code)),
            (BinOp::Eq, _) => format!("({left_code} == {right_code})"),
            (BinOp::NotEq, _) => format!("({left_code} != {right_code})"),
            (BinOp::Lt, _) => format!("({left_code} < {right_code})"),
            (BinOp::LtEq, _) => format!("({left_code} <= {right_code})"),
            (BinOp::Gt, _) => format!("({left_code} > {right_code})"),
            (BinOp::GtEq, _) => format!("({left_code} >= {right_code})"),
            (BinOp::And, CType::Bool) => format!("({left_code} && {right_code})"),
            (BinOp::Or, CType::Bool) => format!("({left_code} || {right_code})"),
            (BinOp::BitAnd, CType::Int) => format!("({left_code} & {right_code})"),
            (BinOp::BitOr, CType::Int) => format!("({left_code} | {right_code})"),
            (BinOp::BitXor, CType::Int) => format!("({left_code} ^ {right_code})"),
            (BinOp::Shl, CType::Int) => format!("({left_code} << {right_code})"),
            (BinOp::Shr, CType::Int) => format!("({left_code} >> {right_code})"),
            (BinOp::Coalesce, _) => {
                return Err(self.unsupported("`??` in the native backend", span))
            }
            _ => return Err(self.unsupported("this binary operator", span)),
        };
        Ok(result)
    }

    /// The type of an expression.
    ///
    /// The checker's type table is keyed by the *start* offset, so a parent and
    /// its first child share a key (`a + b` and `a` both start at `a`). The
    /// table is therefore a fallback, never the primary source: bindings,
    /// function signatures and operators give the type without a collision.
    fn ty(&self, expr: &Expr) -> Cg<CType> {
        let inferred = match &expr.kind {
            ExprKind::Int(_) => Some(CType::Int),
            ExprKind::Float(_) => Some(CType::Float),
            ExprKind::Bool(_) => Some(CType::Bool),
            ExprKind::Text(_) => Some(CType::Text),
            ExprKind::Char(_) => Some(CType::Int),
            ExprKind::Bytes(_) => Some(CType::IntList),
            ExprKind::Range { .. } => Some(CType::Range),
            ExprKind::MapLit(_) => self
                .types
                .get(&expr.span.start)
                .and_then(|ty| self.c_type_from_ty(ty, expr.span).ok()),
            ExprKind::Path(path) => {
                if path.len() == 1 {
                    if let Some(local) = self.lookup(&path[0]) {
                        return Ok(local.ty);
                    }
                    if let Some(global) = self.globals.get(&path[0]) {
                        return Ok(global.ty);
                    }
                }
                if path.len() >= 2 {
                    let enum_path = &path[..path.len() - 1];
                    let variant = path.last().map(String::as_str).unwrap_or("");
                    if let Some(enum_index) = self.resolve_enum_in(self.current_module, enum_path) {
                        if self.enum_constant(enum_index, variant).is_some() {
                            return Ok(self.enum_ctype(enum_index));
                        }
                    }
                }
                if path.len() > 1 {
                    let base = if let Some(local) = self.lookup(&path[0]) {
                        Some(local.ty)
                    } else {
                        self.globals.get(&path[0]).map(|global| global.ty)
                    };
                    if let Some(ty) = base {
                        if let Ok((_, ty)) =
                            self.field_chain(String::new(), ty, &path[1..], expr.span)
                        {
                            return Ok(ty);
                        }
                    }
                }
                if let Some(constant) = self.resolve_constant(path) {
                    return Ok(constant.ty);
                }
                if path.len() == 1 && Self::math_constant_expr(&path[0]).is_some() {
                    return Ok(CType::Float);
                }
                if path.len() == 3
                    && path[0] == "std"
                    && path[1] == "math"
                    && Self::math_constant_expr(&path[2]).is_some()
                {
                    return Ok(CType::Float);
                }
                None
            }
            ExprKind::Field { base, name } => {
                if let ExprKind::Path(path) = &base.kind {
                    if let Some(enum_index) = self.resolve_enum_in(self.current_module, path) {
                        if self.enum_constant(enum_index, name).is_some() {
                            return Ok(self.enum_ctype(enum_index));
                        }
                    }
                    if path.len() == 1 {
                        let mut full = path.clone();
                        full.push(name.clone());
                        if let Some(constant) = self.resolve_constant(&full) {
                            return Ok(constant.ty);
                        }
                    }
                }
                match self.ty(base) {
                    Ok(CType::Struct(index)) => self.structs[index]
                        .fields
                        .iter()
                        .find(|(field, _)| field == name)
                        .map(|(_, ty)| *ty),
                    Ok(CType::Option(id)) => {
                        let inner = self.option_types.borrow()[id];
                        if let CType::Struct(index) = inner {
                            self.structs[index]
                                .fields
                                .iter()
                                .find(|(field, _)| field == name)
                                .map(|(_, ty)| *ty)
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            ExprKind::OptionalField { base, name } => match self.ty(base) {
                Ok(CType::Option(id)) => {
                    let inner = self.option_types.borrow()[id];
                    if let CType::Struct(index) = inner {
                        self.structs[index]
                            .fields
                            .iter()
                            .find(|(field, _)| field == name)
                            .map(|(_, ty)| *ty)
                    } else {
                        None
                    }
                }
                _ => None,
            },
            ExprKind::StructLit { path, .. } => {
                if path.len() == 2 {
                    if let Some(index) = self.resolve_enum_in(self.current_module, &path[..1]) {
                        if self.enums[index].variants.contains_key(&path[1]) {
                            return Ok(self.enum_ctype(index));
                        }
                    }
                }
                self.resolve_struct_in(self.current_module, path)
                    .map(CType::Struct)
            }
            ExprKind::Object(fields) => {
                let _ = fields;
                None
            }
            ExprKind::Array(items) => {
                let item_types: Option<Vec<CType>> =
                    items.iter().map(|item| self.ty(item).ok()).collect();
                if let Some(types) = &item_types {
                    if !types.is_empty()
                        && types
                            .iter()
                            .all(|ty| matches!(ty, CType::Int | CType::Float | CType::Number))
                    {
                        let promoted = if types
                            .iter()
                            .any(|ty| matches!(ty, CType::Float | CType::Number))
                        {
                            CType::Number
                        } else {
                            CType::Int
                        };
                        return Ok(self.intern_list(promoted));
                    }
                }
                let table_element = match self.types.get(&expr.span.start) {
                    Some(Ty::List(inner)) | Some(Ty::Array(inner, _)) => {
                        self.c_type_from_ty(inner, expr.span).ok()
                    }
                    _ => None,
                };
                let first_ty = items.first().and_then(|first| self.ty(first).ok());
                let mut chosen = None;
                if let Some(element) = table_element {
                    let consistent = match first_ty {
                        None => true,
                        Some(first) if first == element => true,
                        Some(CType::Int) if element == CType::Float => true,
                        Some(_) => false,
                    };
                    if consistent || items.is_empty() {
                        chosen = Some(element);
                    }
                }
                if chosen.is_none() {
                    chosen = first_ty;
                }
                chosen.map(|element| self.intern_list(element))
            }
            ExprKind::Variant { name, .. } => match self.types.get(&expr.span.start) {
                Some(Ty::Option(inner)) => self
                    .c_type_from_ty(inner, expr.span)
                    .ok()
                    .map(|inner| CType::Option(self.option_type(inner))),
                Some(Ty::Result(inner, errors)) => {
                    let ok = self.c_type_from_ty(inner, expr.span).ok();
                    let err = self.error_ctype(errors);
                    ok.map(|ok| CType::Result(self.result_type(ok, err)))
                }
                Some(Ty::Named(type_name)) => {
                    let path: Vec<String> = type_name.split('.').map(str::to_string).collect();
                    if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                        if self.enum_constant(index, name).is_some() {
                            Some(self.enum_ctype(index))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            },
            ExprKind::Call { callee, args } => match callee_path(callee) {
                Some(path) if path.len() == 1 => match path[0].as_str() {
                    "print" | "eprintln" | "panic" | "assert" | "write" | "writeln" | "println"
                    | "writeLine" | "eprint" | "flush" => Some(CType::Unit),
                    "readLine" => Some(CType::Option(self.option_type(CType::Text))),
                    "readAll" | "input" => Some(CType::Text),
                    "isolate" => self.isolate_result_type(args),
                    _ => {
                        if let Some(local) = self.lookup(&path[0]) {
                            if let CType::Function(id) = local.ty {
                                return Ok(self.fn_type(id).ret);
                            }
                        }
                        if let Some((struct_name, _)) = self.helper_constructor(&path[0]) {
                            if self.resolve_function(&path).is_none() {
                                if let Some(index) =
                                    self.resolve_struct_in(None, &[struct_name.to_string()])
                                {
                                    return Ok(CType::Struct(index));
                                }
                            }
                        }
                        if let Some(signature) = self.resolve_function(&path) {
                            return Ok(signature.ret);
                        }
                        if let Some(ty) = self.math_call_type(&path[0], args) {
                            return Ok(ty);
                        }
                        if let Some((decl, module)) = self.generic_functions.get(&path[0]).cloned()
                        {
                            let expected = self
                                .types
                                .get(&expr.span.start)
                                .and_then(|ty| self.c_type_from_ty(ty, expr.span).ok());
                            if let Ok(subst) =
                                self.infer_generic_subst(module, &decl, &[], args, expected)
                            {
                                match &decl.ret {
                                    Some(ret) => {
                                        if let Ok(ty) = self.resolve_type_subst(module, ret, &subst)
                                        {
                                            return Ok(ty);
                                        }
                                    }
                                    None => return Ok(CType::Unit),
                                }
                            }
                        }
                        if let Some((decl, module)) = self.generic_structs.get(&path[0]).cloned() {
                            let params: Vec<Param> =
                                if let Some(constructor) = decl.constructors.first() {
                                    constructor.params.clone()
                                } else {
                                    decl.auto_params.clone()
                                };
                            let mut subst = HashMap::new();
                            for (position, param) in params.iter().enumerate() {
                                let Some(arg) = args.get(position) else {
                                    break;
                                };
                                if let Some(actual) = self
                                    .expr_type_robust(&arg.value)
                                    .or_else(|| self.ty(&arg.value).ok())
                                {
                                    self.unify_type_expr(
                                        module,
                                        &param.ty,
                                        actual,
                                        &decl.generics,
                                        &mut subst,
                                    );
                                }
                            }
                            if subst.len() == decl.generics.len() {
                                let concrete: Vec<CType> =
                                    decl.generics.iter().map(|g| subst[g]).collect();
                                let key = self.generic_instance_key(&path[0], &concrete);
                                if let Some(index) = self.generic_struct_instances.get(&key) {
                                    return Ok(CType::Struct(*index));
                                }
                            }
                        }
                        None
                    }
                },
                Some(path) if path.len() == 3 && path[0] == "std" && path[1] == "math" => {
                    self.math_call_type(&path[2], args)
                }
                Some(path) if path.len() == 3 && path[0] == "std" => {
                    self.std_call_type(&path[1], &path[2], args)
                }
                Some(path)
                    if path.len() == 2
                        && (path[0] == "Int" || path[0] == "Float")
                        && path[1] == "parse" =>
                {
                    let value_ty = if path[0] == "Int" {
                        CType::Int
                    } else {
                        CType::Float
                    };
                    let parse_enum = self.main_enums.get("ParseError").copied();
                    let err_ty = parse_enum.map(|index| self.enum_ctype(index));
                    err_ty.map(|err_ty| CType::Result(self.result_type(value_ty, err_ty)))
                }
                Some(path) if path.len() == 2 && path[0] == "TextBuilder" && path[1] == "new" => {
                    Some(CType::TextBuilder)
                }
                Some(path)
                    if path.len() == 2
                        && matches!(
                            path[0].as_str(),
                            "List" | "Map" | "Set" | "Queue" | "Stack" | "Deque" | "Iterator"
                        )
                        && (path[1] == "new" || path[1] == "of") =>
                {
                    let table_ty = self
                        .types
                        .get(&expr.span.start)
                        .and_then(|ty| self.c_type_from_ty(ty, expr.span).ok());
                    if let Some(ty) = table_ty {
                        Some(ty)
                    } else {
                        let default_elem = if path[0] == "List" {
                            CType::Text
                        } else {
                            CType::Int
                        };
                        let elem = args
                            .first()
                            .and_then(|arg| self.ty(&arg.value).ok())
                            .unwrap_or(default_elem);
                        let second = args
                            .get(1)
                            .and_then(|a| self.ty(&a.value).ok())
                            .unwrap_or(CType::Int);
                        Some(match path[0].as_str() {
                            "List" => self.intern_list(elem),
                            "Map" => CType::Map(self.intern_map(elem, second)),
                            "Set" => CType::Set(self.intern_elem(elem)),
                            "Queue" => CType::Queue(self.intern_elem(elem)),
                            "Stack" => CType::Stack(self.intern_elem(elem)),
                            "Deque" => CType::Deque(self.intern_elem(elem)),
                            _ => CType::Iterator(self.intern_elem(elem)),
                        })
                    }
                }
                Some(path) if path.len() == 2 && path[0] == "Regex" && path[1] == "new" => {
                    let parse_enum = self.main_enums.get("ParseError").copied();
                    parse_enum.map(|index| {
                        CType::Result(self.result_type(CType::Regex, self.enum_ctype(index)))
                    })
                }
                Some(path)
                    if path.len() == 2
                        && path[0] == "Json"
                        && (path[1] == "parse"
                            || path[1] == "stringify"
                            || path[1] == "encode") =>
                {
                    let json_enum = self.main_enums.get("JsonError").copied();
                    json_enum.map(|index| {
                        let ok = if path[1] == "parse" {
                            CType::Json
                        } else {
                            CType::Text
                        };
                        CType::Result(self.result_type(ok, self.enum_ctype(index)))
                    })
                }
                Some(path) => {
                    if path.len() == 2 {
                        if let Some(index) = self.resolve_enum_in(self.current_module, &path[..1]) {
                            if self.enums[index].variants.contains_key(&path[1]) {
                                return Ok(self.enum_ctype(index));
                            }
                        }
                    }
                    self.resolve_function(&path).map(|signature| signature.ret)
                }
                None => {
                    if let ExprKind::Path(path) = &callee.kind {
                        if path.len() == 2 {
                            if let Some(index) =
                                self.resolve_enum_in(self.current_module, &path[..1])
                            {
                                if self.enums[index].variants.contains_key(&path[1]) {
                                    return Ok(self.enum_ctype(index));
                                }
                            }
                        }
                    }
                    None
                }
            },
            ExprKind::MethodCall {
                receiver,
                name,
                args,
                ..
            } => self
                .expr_type_robust(receiver)
                .or_else(|| self.ty(receiver).ok())
                .and_then(|receiver| self.method_result_type(receiver, name, args)),
            ExprKind::If { .. } => match self.types.get(&expr.span.start) {
                Some(ty) if !matches!(ty, Ty::Unknown) => self.c_type_from_ty(ty, expr.span).ok(),
                _ => None,
            },
            ExprKind::Unary { op, expr: inner } => match op {
                UnOp::Not => Some(CType::Bool),
                _ => self.ty(inner).ok(),
            },
            ExprKind::Binary { op, left, right } => match op {
                BinOp::Eq
                | BinOp::NotEq
                | BinOp::Lt
                | BinOp::LtEq
                | BinOp::Gt
                | BinOp::GtEq
                | BinOp::And
                | BinOp::Or => Some(CType::Bool),
                BinOp::Coalesce => match self.ty(left) {
                    Ok(CType::Option(id)) => Some(self.option_types.borrow()[id]),
                    _ => self.ty(right).ok(),
                },
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                    Some(CType::Int)
                }
                _ => {
                    let left_ty = self.ty(left).ok();
                    let right_ty = self.ty(right).ok();
                    match (left_ty, right_ty) {
                        (Some(CType::Number), Some(other))
                            if matches!(other, CType::Int | CType::Float | CType::Number) =>
                        {
                            Some(CType::Number)
                        }
                        (Some(other), Some(CType::Number))
                            if matches!(other, CType::Int | CType::Float | CType::Number) =>
                        {
                            Some(CType::Number)
                        }
                        (Some(CType::Int), Some(CType::Float))
                        | (Some(CType::Float), Some(CType::Int)) => Some(CType::Float),
                        (Some(ty), _) => Some(ty),
                        _ => None,
                    }
                }
            },
            ExprKind::Cast { ty, .. } => self.resolve_type(ty).ok(),
            ExprKind::Try(inner) => match self.ty(inner) {
                Ok(CType::Result(id)) => Some(self.result_types.borrow()[id].0),
                Ok(other) => Some(other),
                Err(_) => None,
            },
            ExprKind::Catch { expr: inner, .. } => match self.ty(inner) {
                Ok(CType::Result(id)) => Some(self.result_types.borrow()[id].0),
                Ok(other) => Some(other),
                Err(_) => None,
            },
            ExprKind::Index { base, .. } => match self.ty(base) {
                Ok(CType::Json) => Some(CType::Option(self.option_type(CType::Json))),
                Ok(CType::Map(id)) => {
                    let value = self
                        .map_types
                        .borrow()
                        .get(id)
                        .map(|pair| pair.1)
                        .unwrap_or(CType::Int);
                    Some(CType::Option(self.option_type(value)))
                }
                Ok(ty) => self.list_info(ty).map(|(element, _, _, _)| element),
                _ => None,
            },
            ExprKind::GenericCall {
                path,
                type_args,
                args,
            } => {
                if path.len() == 1 {
                    if let Some((decl, module)) = self.generic_functions.get(&path[0]).cloned() {
                        if let Ok(subst) =
                            self.infer_generic_subst(module, &decl, type_args, args, None)
                        {
                            match &decl.ret {
                                Some(ret) => {
                                    if let Ok(ty) = self.resolve_type_subst(module, ret, &subst) {
                                        return Ok(ty);
                                    }
                                }
                                None => return Ok(CType::Unit),
                            }
                        }
                    }
                }
                if path.len() == 1 && self.generic_structs.contains_key(&path[0]) {
                    let mut concrete = Vec::new();
                    let mut ok = true;
                    for ty in type_args {
                        match self.resolve_type_in(self.current_module, ty) {
                            Ok(ty) => concrete.push(ty),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok {
                        let key = self.generic_instance_key(&path[0], &concrete);
                        if let Some(index) = self.generic_struct_instances.get(&key) {
                            return Ok(CType::Struct(*index));
                        }
                    }
                }
                if path.len() == 2
                    && (path[1] == "new" || path[1] == "of")
                    && type_args.len() == 1
                    && matches!(
                        path[0].as_str(),
                        "List" | "Set" | "Queue" | "Stack" | "Deque" | "Iterator"
                    )
                {
                    if let Ok(elem) = self.resolve_type_in(self.current_module, &type_args[0]) {
                        return Ok(match path[0].as_str() {
                            "List" => self.intern_list(elem),
                            "Set" => CType::Set(self.intern_elem(elem)),
                            "Queue" => CType::Queue(self.intern_elem(elem)),
                            "Stack" => CType::Stack(self.intern_elem(elem)),
                            "Deque" => CType::Deque(self.intern_elem(elem)),
                            _ => CType::Iterator(self.intern_elem(elem)),
                        });
                    }
                }
                if path.len() == 2 && path[1] == "new" && path[0] == "Map" && type_args.len() == 2 {
                    if let (Ok(key), Ok(value)) = (
                        self.resolve_type_in(self.current_module, &type_args[0]),
                        self.resolve_type_in(self.current_module, &type_args[1]),
                    ) {
                        return Ok(CType::Map(self.intern_map(key, value)));
                    }
                }
                if path.len() == 2 && path[0] == "Json" && path[1] == "decode" {
                    let ty = self.resolve_type(&type_args[0]).ok();
                    let json_enum = self.main_enums.get("JsonError").copied();
                    match (ty, json_enum) {
                        (Some(ty), Some(index)) => {
                            Some(CType::Result(self.result_type(ty, self.enum_ctype(index))))
                        }
                        _ => None,
                    }
                } else if path.len() == 3
                    && path[0] == "std"
                    && path[1] == "data"
                    && matches!(path[2].as_str(), "deserialize" | "fromJson")
                {
                    let ty = type_args.first().and_then(|t| self.resolve_type(t).ok());
                    let json_enum = self.main_enums.get("JsonError").copied();
                    match (ty, json_enum) {
                        (Some(ty), Some(index)) => {
                            Some(CType::Result(self.result_type(ty, self.enum_ctype(index))))
                        }
                        _ => None,
                    }
                } else if path.len() == 3
                    && path[0] == "std"
                    && path[1] == "concurrent"
                    && path[2] == "channel"
                {
                    let inner = type_args
                        .first()
                        .and_then(|t| self.resolve_type(t).ok())
                        .unwrap_or(CType::Int);
                    Some(CType::Ext(ExtType::Channel(self.intern_elem(inner))))
                } else if path.len() == 3
                    && path[0] == "std"
                    && path[1] == "concurrent"
                    && path[2] == "mutex"
                {
                    let inner = type_args
                        .first()
                        .and_then(|t| self.resolve_type(t).ok())
                        .unwrap_or(CType::Int);
                    Some(CType::Ext(ExtType::Mutex(self.intern_elem(inner))))
                } else if path.len() == 3 && path[0] == "std" {
                    self.std_call_result_type(&path[1], &path[2], args)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(ty) = inferred {
            return Ok(ty);
        }
        match self.types.get(&expr.span.start) {
            Some(ty) if !matches!(ty, Ty::Unknown) => self.c_type_from_ty(ty, expr.span),
            _ => Err(Diagnostic::error(
                "N003",
                "the native backend has no type for this expression",
                expr.span,
            )
            .with_note("this is a compiler bug; please report it")),
        }
    }

    fn static_ext_result_type(&self, path: &[String], _args: &[Arg]) -> Option<CType> {
        let parse = || {
            self.main_enums
                .get("ParseError")
                .map(|i| self.enum_ctype(*i))
        };
        match (
            path.get(0).map(String::as_str),
            path.get(1).map(String::as_str),
        ) {
            (
                Some("Duration"),
                Some(
                    "zero" | "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes"
                    | "fromHours",
                ),
            ) => Some(CType::Duration),
            (Some("DateTime"), Some("now" | "unixEpoch" | "fromMillis")) => Some(CType::DateTime),
            (Some("DateTime"), Some("parse" | "fromParts")) => {
                Some(CType::Result(self.result_type(CType::DateTime, parse()?)))
            }
            _ => None,
        }
    }

    fn ext_method_result_type(&self, receiver: CType, name: &str) -> Option<CType> {
        let io = || self.main_enums.get("IOError").map(|i| self.enum_ctype(*i));
        let media = || {
            self.main_enums
                .get("MediaError")
                .map(|i| self.enum_ctype(*i))
        };
        let db = || self.main_enums.get("DbError").map(|i| self.enum_ctype(*i));
        let res = |ok: CType, err: Option<CType>| Some(CType::Result(self.result_type(ok, err?)));
        match receiver {
            CType::Duration => match name {
                "asNanos" | "asMillis" | "asSeconds" | "asMinutes" | "asHours" | "asDays"
                | "toMillis" | "toSeconds" => Some(CType::Int),
                "asFloatSeconds" => Some(CType::Float),
                "isZero" | "isNegative" => Some(CType::Bool),
                "abs" | "negate" | "plus" | "minus" | "multipliedBy" => Some(CType::Duration),
                "toText" | "formatDuration" => Some(CType::Text),
                _ => None,
            },
            CType::DateTime => match name {
                "epochMillis" | "epochSeconds" | "year" | "month" | "day" | "hour" | "minute"
                | "second" | "millisecond" | "weekday" | "dayOfYear" | "zoneOffsetMinutes" => {
                    Some(CType::Int)
                }
                "add" | "subtract" | "toUtc" | "withZoneOffset" => Some(CType::DateTime),
                "difference" => Some(CType::Duration),
                "isBefore" | "isAfter" => Some(CType::Bool),
                "formatIso" | "format" | "toText" => Some(CType::Text),
                _ => None,
            },
            CType::Ext(ExtType::AtomicInt) => match name {
                "load" | "add" | "sub" | "fetchAdd" | "exchange" => Some(CType::Int),
                "compareExchange" => Some(CType::Bool),
                _ => None,
            },
            CType::Ext(ExtType::Channel(id)) => match name {
                "send" | "trySend" | "isClosed" | "isEmpty" => Some(CType::Bool),
                "recv" | "tryRecv" => {
                    let elem = self
                        .elem_types
                        .borrow()
                        .get(id)
                        .copied()
                        .unwrap_or(CType::Int);
                    Some(CType::Option(self.option_type(elem)))
                }
                "len" => Some(CType::Int),
                _ => None,
            },
            CType::Ext(ExtType::Mutex(id)) => match name {
                "get" | "replace" | "update" => {
                    let elem = self
                        .elem_types
                        .borrow()
                        .get(id)
                        .copied()
                        .unwrap_or(CType::Int);
                    Some(elem)
                }
                _ => None,
            },
            CType::Ext(ExtType::TaskQueue) => match name {
                "runNext" | "isEmpty" => Some(CType::Bool),
                "runAll" | "len" => Some(CType::Int),
                _ => None,
            },
            CType::Ext(ExtType::Image) => match name {
                "width" | "height" => Some(CType::Int),
                "getPixel" | "pixelAt" => Some(CType::Option(self.option_type(CType::IntList))),
                "toRgba" | "pixels" | "toPpm" | "toBmp" => Some(CType::IntList),
                "setPixel" => res(CType::Unit, media()),
                _ => None,
            },
            CType::Ext(ExtType::Database) => match name {
                "tables" => Some(CType::TextList),
                "createTable" | "dropTable" | "save" => res(CType::Unit, db()),
                "insert" | "count" => res(CType::Int, db()),
                "all" => {
                    let inner = self.intern_list(CType::Json);
                    res(inner, db())
                }
                "ids" => res(CType::IntList, db()),
                "get" => {
                    let opt = self.option_type(CType::Json);
                    res(CType::Option(opt), db())
                }
                "update" | "delete" => res(CType::Bool, db()),
                "toJson" => Some(CType::Json),
                "path" => Some(CType::Text),
                _ => None,
            },
            CType::Ext(ExtType::BufferedReader) => match name {
                "readLine" => res(CType::Option(self.option_type(CType::Text)), io()),
                "readAll" | "readToEnd" => res(CType::Text, io()),
                "readChunk" | "readBytes" => res(CType::IntList, io()),
                _ => None,
            },
            CType::Ext(ExtType::BufferedWriter) => match name {
                "contents" => Some(CType::Text),
                "byteLen" => Some(CType::Int),
                "write" | "writeLine" | "writeBytes" | "flush" => res(CType::Int, io()),
                _ => None,
            },
            CType::ArgParser => match name {
                "help" | "format" => Some(CType::Text),
                "parse" => Some(CType::Result(
                    self.result_type(
                        CType::ParsedArgs,
                        self.main_enums
                            .get("ParseError")
                            .map(|i| self.enum_ctype(*i))?,
                    ),
                )),
                _ => None,
            },
            CType::ParsedArgs => match name {
                "flag" | "help" => Some(CType::Bool),
                "option" | "positional" | "command" => {
                    Some(CType::Option(self.option_type(CType::Text)))
                }
                "commandArgs" => Some(CType::Option(self.option_type(CType::ParsedArgs))),
                "optionAll" | "positionals" => Some(CType::TextList),
                "optionOr" | "format" => Some(CType::Text),
                _ => None,
            },
            _ => None,
        }
    }

    fn closure_return_type(&self, arg: &Arg) -> Option<CType> {
        match &arg.value.kind {
            ExprKind::Closure { body, .. } => self.ty(body).ok().or_else(|| {
                self.types
                    .get(&body.span.start)
                    .and_then(|ty| self.c_type_from_ty(ty, body.span).ok())
            }),
            _ => match self.ty(&arg.value).ok()? {
                CType::Function(fid) => Some(self.fn_type(fid).ret),
                _ => None,
            },
        }
    }

    fn method_result_type(&self, receiver: CType, name: &str, args: &[Arg]) -> Option<CType> {
        if let CType::Option(id) = receiver {
            let inner = self.option_types.borrow()[id];
            let list = || self.intern_list(inner);
            return match name {
                "isSome" | "isNone" => Some(CType::Bool),
                "unwrap" | "unwrapOr" | "expect" | "unwrapOrElse" => Some(inner),
                "map" | "filter" | "orElse" => Some(receiver),
                "andThen" => Some(
                    args.first()
                        .and_then(|a| self.closure_return_type(a))
                        .map(|ret| {
                            if matches!(ret, CType::Option(_)) {
                                ret
                            } else {
                                CType::Option(self.option_type(ret))
                            }
                        })
                        .unwrap_or(receiver),
                ),
                "okOr" | "toResult" => args
                    .first()
                    .and_then(|a| self.ty(&a.value).ok())
                    .map(|err| CType::Result(self.result_type(inner, err))),
                "toList" | "intoList" => Some(list()),
                _ => None,
            };
        }
        if let CType::Result(id) = receiver {
            let (ok_ty, err_ty) = self.result_types.borrow()[id];
            let ret_closure = args.first().and_then(|a| self.closure_return_type(a));
            return match name {
                "isOk" | "isErr" => Some(CType::Bool),
                "unwrap" | "unwrapOr" | "unwrapOrElse" | "expect" | "unwrapErr" | "expectErr" => {
                    Some(ok_ty)
                }
                "ok" | "err" | "okOption" => {
                    Some(CType::Option(self.option_type(if name == "err" {
                        err_ty
                    } else {
                        ok_ty
                    })))
                }
                "map" => Some(
                    ret_closure
                        .map(|ret| CType::Result(self.result_type(ret, err_ty)))
                        .unwrap_or(receiver),
                ),
                "mapErr" => Some(
                    ret_closure
                        .map(|ret| CType::Result(self.result_type(ok_ty, ret)))
                        .unwrap_or(receiver),
                ),
                "andThen" => Some(
                    ret_closure
                        .map(|ret| {
                            if matches!(ret, CType::Result(_)) {
                                ret
                            } else {
                                CType::Result(self.result_type(ret, err_ty))
                            }
                        })
                        .unwrap_or(receiver),
                ),
                "toList" | "intoList" => Some(self.intern_list(ok_ty)),
                _ => None,
            };
        }
        let io = self.io_error_ty()?;
        if let CType::Capability(kind) = receiver {
            return match (kind, name) {
                (CapKind::Args, "len") => Some(CType::Int),
                (CapKind::Args, "get")
                | (CapKind::Args, "first")
                | (CapKind::Env, "get")
                | (CapKind::System, "executablePath")
                | (CapKind::Stdin, "readLine") => {
                    Some(CType::Option(self.option_type(CType::Text)))
                }
                (CapKind::Args, "all") | (CapKind::Assets, "entries") => Some(CType::TextList),
                (CapKind::Args, "isEmpty")
                | (CapKind::Args, "contains")
                | (CapKind::Assets, "exists")
                | (CapKind::Env, "contains") => Some(CType::Bool),
                (CapKind::Env, "getOrElse") => Some(CType::Text),
                (CapKind::Env, "entries") => self
                    .find_tuple_struct(&[CType::Text, CType::Text])
                    .map(|index| self.intern_list(CType::Struct(index))),
                (CapKind::Assets, "readText") => {
                    Some(CType::Result(self.result_type(CType::Text, io)))
                }
                (CapKind::Assets, "readBytes") => {
                    Some(CType::Result(self.result_type(CType::IntList, io)))
                }
                (CapKind::System, "osName")
                | (CapKind::System, "arch")
                | (CapKind::System, "family")
                | (CapKind::System, "pathSeparator")
                | (CapKind::System, "lineSeparator")
                | (CapKind::System, "tempDir") => Some(CType::Text),
                (CapKind::System, "currentDir") => {
                    Some(CType::Result(self.result_type(CType::Text, io)))
                }
                (CapKind::System, "cpuCount") | (CapKind::System, "processId") => Some(CType::Int),
                (CapKind::Clock, "nowMillis")
                | (CapKind::Clock, "monotonicMillis")
                | (CapKind::Clock, "nowSeconds") => Some(CType::Int),
                (CapKind::Clock, "sleep") => Some(CType::Unit),
                (CapKind::Stdin, "readAll") => Some(CType::Text),
                (CapKind::Stdin, "readText") => {
                    Some(CType::Result(self.result_type(CType::Text, io)))
                }
                (CapKind::Stdout, "write" | "writeLine")
                | (CapKind::Stderr, "write" | "writeLine") => Some(CType::Unit),
                (CapKind::Stdout, "flush") | (CapKind::Stderr, "flush") => Some(CType::Unit),
                (CapKind::Fs, "readText") => Some(CType::Result(self.result_type(CType::Text, io))),
                (
                    CapKind::Fs,
                    "writeText" | "appendText" | "createDir" | "createDirAll" | "removeFile"
                    | "removeDir" | "removeDirAll" | "copy" | "rename" | "symlink" | "setReadOnly",
                ) => Some(CType::Result(self.result_type(CType::Unit, io))),
                (CapKind::Fs, "readBytes") => {
                    Some(CType::Result(self.result_type(CType::IntList, io)))
                }
                (CapKind::Fs, "writeBytes") => {
                    Some(CType::Result(self.result_type(CType::Unit, io)))
                }
                (CapKind::Fs, "exists" | "isFile" | "isDir" | "isSymlink" | "isReadOnly") => {
                    Some(CType::Bool)
                }
                (CapKind::Fs, "listDir" | "walk") => {
                    Some(CType::Result(self.result_type(CType::TextList, io)))
                }
                (CapKind::Fs, "size" | "modifiedMillis") => {
                    Some(CType::Result(self.result_type(CType::Int, io)))
                }
                (CapKind::Fs, "openRead" | "openWrite" | "openAppend") => {
                    Some(CType::Result(self.result_type(CType::File, io)))
                }
                _ => None,
            };
        }
        if receiver == CType::File {
            return match name {
                "readLine" => Some(CType::Result(
                    self.result_type(CType::Option(self.option_type(CType::Text)), io),
                )),
                "readAll" => Some(CType::Result(self.result_type(CType::Text, io))),
                "readBytes" => Some(CType::Result(self.result_type(CType::IntList, io))),
                "write" | "writeLine" | "writeBytes" | "flush" | "close" => {
                    Some(CType::Result(self.result_type(CType::Unit, io)))
                }
                "isClosed" => Some(CType::Bool),
                _ => None,
            };
        }
        if let CType::Set(id) = receiver {
            let elem = self.elem_types.borrow()[id];
            return match name {
                "len" | "count" => Some(CType::Int),
                "isEmpty" | "contains" | "insert" | "add" | "remove" | "isSubsetOf"
                | "isSupersetOf" | "any" | "all" => Some(CType::Bool),
                "clear" => Some(CType::Unit),
                "values" | "toList" | "sorted" => Some(self.intern_list(elem)),
                "first" => Some(CType::Option(self.option_type(elem))),
                "union" | "intersection" | "difference" | "symmetricDifference" | "filter" => {
                    Some(receiver)
                }
                "iter" => Some(CType::Iterator(self.intern_elem(elem))),
                "map" => args
                    .first()
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => {
                            Some(CType::Iterator(self.intern_elem(self.fn_type(id).ret)))
                        }
                        _ => None,
                    }),
                "fold" => args
                    .get(1)
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => Some(self.fn_type(id).ret),
                        _ => None,
                    }),
                _ => None,
            };
        }
        if let CType::Queue(id) | CType::Stack(id) | CType::Deque(id) = receiver {
            let elem = self.elem_types.borrow()[id];
            return match name {
                "len" | "count" => Some(CType::Int),
                "isEmpty" | "contains" => Some(CType::Bool),
                "clear" | "enqueue" | "push" | "pushFront" | "pushBack" => Some(CType::Unit),
                "values" | "toList" => Some(self.intern_list(elem)),
                "dequeue" | "pop" | "popFront" | "popBack" | "front" | "back" | "peek" => {
                    Some(CType::Option(self.option_type(elem)))
                }
                "iter" => Some(CType::Iterator(self.intern_elem(elem))),
                _ => None,
            };
        }
        if let CType::Iterator(id) = receiver {
            let elem = self.elem_types.borrow()[id];
            let list = || self.intern_list(elem);
            let iter_of = |inner: CType| CType::Iterator(self.intern_elem(inner));
            let closure_ret = |name: &str| -> Option<CType> {
                let fn_ty = args.first().and_then(|arg| self.ty(&arg.value).ok())?;
                let CType::Function(fid) = fn_ty else {
                    return None;
                };
                let function = self.fn_type(fid);
                Some(match name {
                    "map" => iter_of(function.ret),
                    "flatMap" => match function.ret {
                        CType::Iterator(inner_id) => CType::Iterator(inner_id),
                        other => self
                            .list_info(other)
                            .map(|(inner, _, _, _)| iter_of(inner))
                            .unwrap_or_else(|| iter_of(elem)),
                    },
                    "fold" => function.ret,
                    _ => CType::Bool,
                })
            };
            return match name {
                "next" | "peek" => Some(CType::Option(self.option_type(elem))),
                "toList" | "collect" => Some(list()),
                "take" | "skip" | "filter" | "takeWhile" => Some(iter_of(elem)),
                "map" | "flatMap" => closure_ret(name),
                "enumerate" => {
                    let tuple = self
                        .find_tuple_struct(&[CType::Int, elem])
                        .map(CType::Struct)
                        .unwrap_or(CType::Int);
                    Some(iter_of(tuple))
                }
                "zip" => {
                    let other = args.first().and_then(|arg| {
                        self.expr_type_robust(&arg.value)
                            .or_else(|| self.ty(&arg.value).ok())
                    })?;
                    let CType::Iterator(other_id) = other else {
                        return None;
                    };
                    let other_elem = self.elem_types.borrow()[other_id];
                    let tuple = self
                        .find_tuple_struct(&[elem, other_elem])
                        .map(CType::Struct)
                        .unwrap_or(CType::Int);
                    Some(iter_of(tuple))
                }
                "chain" => Some(iter_of(elem)),
                "sum" | "min" | "max" => Some(elem),
                "count" => Some(CType::Int),
                "any" | "all" => Some(CType::Bool),
                "find" => Some(CType::Option(self.option_type(elem))),
                "findIndex" => Some(CType::Option(self.option_type(CType::Int))),
                "fold" => closure_ret("fold"),
                "reduce" => Some(CType::Option(self.option_type(elem))),
                "toSet" => Some(CType::Set(self.intern_elem(elem))),
                "join" => Some(CType::Text),
                "each" | "forEach" => Some(CType::Unit),
                _ => None,
            };
        }
        if let CType::Struct(index) = receiver {
            if let Some(signature) = self.methods.get(&(index, name.to_string())) {
                return Some(signature.ret);
            }
        }
        if let CType::Enum(index) | CType::PayloadEnum(index) = receiver {
            if let Some(signature) = self.enum_methods.get(&(index, name.to_string())) {
                return Some(signature.ret);
            }
        }
        if let Some((element, _, _, _)) = self.list_info(receiver) {
            return match name {
                "len" | "count" => Some(CType::Int),
                "isEmpty" | "contains" | "any" | "all" | "remove" => Some(CType::Bool),
                "get" | "first" | "last" | "pop" | "find" | "removeAt" => {
                    Some(CType::Option(self.option_type(element)))
                }
                "indexOf" | "lastIndexOf" | "findIndex" => {
                    Some(CType::Option(self.option_type(CType::Int)))
                }
                "push" | "add" | "clear" | "reverse" | "sort" | "sortBy" | "insert" | "forEach"
                | "retain" => Some(CType::Unit),
                "join" => Some(CType::Text),
                "iter" | "iterate" => Some(CType::Iterator(self.intern_elem(element))),
                "toSet" => Some(CType::Set(self.intern_elem(element))),
                "toQueue" => Some(CType::Queue(self.intern_elem(element))),
                "toStack" => Some(CType::Stack(self.intern_elem(element))),
                "toDeque" => Some(CType::Deque(self.intern_elem(element))),
                "filter" | "reversed" | "sorted" | "sortedBy" | "take" | "drop" => Some(receiver),
                "chunked" => Some(self.intern_list(self.intern_list(element))),
                "map" => args
                    .first()
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => Some(self.fn_type(id).ret),
                        _ => None,
                    })
                    .map(|ret| self.intern_list(ret)),
                "flatMap" => args
                    .first()
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => Some(self.fn_type(id).ret),
                        _ => None,
                    }),
                "fold" => args
                    .get(1)
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => Some(self.fn_type(id).ret),
                        _ => None,
                    })
                    .or_else(|| args.first().and_then(|arg| self.ty(&arg.value).ok())),
                "reduce" => args
                    .first()
                    .and_then(|arg| self.ty(&arg.value).ok())
                    .and_then(|ty| match ty {
                        CType::Function(id) => Some(self.fn_type(id).ret),
                        _ => None,
                    })
                    .map(|ret| CType::Option(self.option_type(ret))),
                _ => None,
            };
        }
        match receiver {
            CType::Text => match name {
                "len" | "byteLen" => Some(CType::Int),
                "isEmpty" | "contains" | "startsWith" | "endsWith" | "equals" => Some(CType::Bool),
                "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual" => Some(CType::Int),
                "iter" | "iterate" => Some(CType::Iterator(self.intern_elem(CType::Int))),
                "trim" | "trimStart" | "trimEnd" | "toLower" | "toUpper" | "replace" | "clone"
                | "toText" | "reverse" | "repeat" | "padStart" | "padEnd" => Some(CType::Text),
                "split" | "splitWhitespace" | "lines" | "chars" => Some(CType::TextList),
                "bytes" => Some(CType::IntList),
                "indexOf" | "lastIndexOf" | "codePointAt" => {
                    Some(CType::Option(self.option_type(CType::Int)))
                }
                "slice" | "charAt" => Some(CType::Option(self.option_type(CType::Text))),
                _ => None,
            },
            CType::Map(id) => {
                let (key_ty, value_ty) = *self.map_types.borrow().get(id)?;
                match name {
                    "len" | "count" => Some(CType::Int),
                    "isEmpty" | "contains" | "containsKey" | "containsValue" => Some(CType::Bool),
                    "remove" => Some(CType::Option(self.option_type(value_ty))),
                    "clear" | "insert" => Some(CType::Unit),
                    "get" => Some(CType::Option(self.option_type(value_ty))),
                    "getOrElse" | "getOrInsert" => Some(value_ty),
                    "keys" => Some(self.intern_list(key_ty)),
                    "values" => Some(self.intern_list(value_ty)),
                    "merge" | "mapValues" => Some(receiver),
                    "clone" => Some(receiver),
                    _ => None,
                }
            }
            CType::Range => match name {
                "start" | "end" | "len" => Some(CType::Int),
                "isInclusive" => Some(CType::Bool),
                "contains" => Some(CType::Bool),
                "toText" | "clone" => Some(CType::Range),
                _ => None,
            },
            CType::Json => match name {
                "asText" | "text" => Some(CType::Option(self.option_type(CType::Text))),
                "asInt" | "int" => Some(CType::Option(self.option_type(CType::Int))),
                "asFloat" | "float" => Some(CType::Option(self.option_type(CType::Float))),
                "asBool" | "bool" => Some(CType::Option(self.option_type(CType::Bool))),
                "asArray" | "asList" | "array" => {
                    let list = self.intern_list(CType::Json);
                    Some(CType::Option(self.option_type(list)))
                }
                "has" => Some(CType::Bool),
                "object" => Some(CType::Option(self.option_type(CType::Json))),
                "len" => Some(CType::Int),
                "at" | "get" => Some(CType::Option(self.option_type(CType::Json))),
                "require" => {
                    let json_enum = self.main_enums.get("JsonError").copied()?;
                    Some(CType::Result(
                        self.result_type(CType::Json, self.enum_ctype(json_enum)),
                    ))
                }
                "toText" | "clone" => Some(CType::Json),
                _ => None,
            },
            CType::TextBuilder => match name {
                "len" => Some(CType::Int),
                "isEmpty" => Some(CType::Bool),
                "build" | "format" => Some(CType::Text),
                "append" | "appendLine" | "appendChar" | "appendInt" | "appendFloat"
                | "appendBool" | "clear" => Some(CType::Unit),
                _ => None,
            },
            CType::Regex => match name {
                "pattern" => Some(CType::Text),
                "groupCount" => Some(CType::Int),
                "isMatch" => Some(CType::Bool),
                "find" => Some(CType::Option(self.option_type(CType::Text))),
                "findIndex" => Some(CType::Option(self.option_type(CType::Int))),
                "findAll" | "split" => Some(CType::TextList),
                "replace" => Some(CType::Text),
                _ => None,
            },
            CType::Int => match name {
                "toText" | "toUpper" | "toLower" => Some(CType::Text),
                "clone" | "hash" | "min" | "max" | "clamp" => Some(CType::Int),
                "equals" => Some(CType::Bool),
                "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual" => Some(CType::Int),
                _ => None,
            },
            CType::Float => match name {
                "sqrt" | "abs" | "min" | "max" | "clamp" => Some(CType::Float),
                "toText" | "clone" => Some(CType::Text),
                "hash" => Some(CType::Int),
                "isFinite" => Some(CType::Bool),
                "toInt" | "roundToInt" => Some(CType::Option(self.option_type(CType::Int))),
                "equals" => Some(CType::Bool),
                "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual" => Some(CType::Int),
                _ => None,
            },
            CType::Bool => match name {
                "toText" => Some(CType::Text),
                "clone" => Some(CType::Bool),
                "equals" => Some(CType::Bool),
                "compare" | "lessThan" | "lessThanOrEqual" | "greaterThan"
                | "greaterThanOrEqual" => Some(CType::Int),
                _ => None,
            },
            CType::Result(id) => {
                let (ok_ty, err_ty) = *self.result_types.borrow().get(id)?;
                match name {
                    "isOk" | "isErr" => Some(CType::Bool),
                    "ok" => Some(CType::Option(self.option_type(ok_ty))),
                    "err" => Some(CType::Option(self.option_type(err_ty))),
                    "unwrap" | "unwrapOr" | "unwrapOrElse" => Some(ok_ty),
                    "map" => args
                        .first()
                        .and_then(|arg| self.ty(&arg.value).ok())
                        .and_then(|ty| match ty {
                            CType::Function(id) => Some(self.fn_type(id).ret),
                            _ => None,
                        })
                        .map(|ret| CType::Result(self.result_type(ret, err_ty))),
                    "mapErr" => args
                        .first()
                        .and_then(|arg| self.ty(&arg.value).ok())
                        .and_then(|ty| match ty {
                            CType::Function(id) => Some(self.fn_type(id).ret),
                            _ => None,
                        })
                        .map(|ret| CType::Result(self.result_type(ok_ty, ret))),
                    "andThen" => Some(
                        args.first()
                            .and_then(|arg| self.ty(&arg.value).ok())
                            .and_then(|ty| match ty {
                                CType::Function(id) => match self.fn_type(id).ret {
                                    CType::Result(..) => Some(self.fn_type(id).ret),
                                    _ => None,
                                },
                                _ => None,
                            })
                            .unwrap_or(receiver),
                    ),
                    _ => None,
                }
            }
            CType::Option(id) => {
                let inner = *self.option_types.borrow().get(id)?;
                match name {
                    "isSome" | "isNone" | "contains" => Some(CType::Bool),
                    "unwrap" | "unwrapOr" | "unwrapOrElse" | "expect" => Some(inner),
                    "filter" | "orElse" | "inspect" => Some(receiver),
                    "map" => args
                        .first()
                        .and_then(|arg| self.ty(&arg.value).ok())
                        .and_then(|ty| match ty {
                            CType::Function(id) => Some(self.fn_type(id).ret),
                            _ => None,
                        })
                        .map(|ret| CType::Option(self.option_type(ret))),
                    "andThen" => Some(
                        args.first()
                            .and_then(|arg| self.closure_return_type(arg))
                            .filter(|ret| matches!(ret, CType::Option(_)))
                            .unwrap_or(receiver),
                    ),
                    _ => None,
                }
            }
            _ => self.ext_method_result_type(receiver, name),
        }
    }

    fn default_value(&self, ty: CType) -> String {
        match ty {
            CType::Int => "0".into(),
            CType::Float => "0.0".into(),
            CType::Bool => "false".into(),
            CType::Text => "m_text(\"\")".into(),
            CType::TextList => "m_text_list(0, NULL)".into(),
            CType::IntList => "m_int_list(0, NULL)".into(),
            CType::Unit => "0".into(),
            CType::Struct(index) => format!("({}){{0}}", self.c_type_name(CType::Struct(index))),
            CType::Function(_) => "((MClosure){NULL, NULL})".into(),
            CType::Number => "m_num_int(0)".into(),
            CType::Pointer => "NULL".into(),
            CType::Option(id) => format!("m_opt_{id}_none()"),
            CType::Result(id) => format!("((mres_{id}){{0}})"),
            CType::StructList(index) => format!("m_lstruct_{}_empty()", self.structs[index].c_name),
            CType::Enum(index) | CType::PayloadEnum(index) => {
                format!("(({}){{0}})", self.enums[index].c_name)
            }
            CType::List(index) => format!("m_list_{index}_empty()"),
            CType::Capability(_) => "0".into(),
            CType::Ext(_) => "NULL".into(),
            CType::Duration => "0".into(),
            CType::DateTime => "m_rt_datetime_epoch()".into(),
            CType::Json => "m_rt_json_null()".into(),
            CType::Regex | CType::File | CType::ArgParser | CType::ParsedArgs => "NULL".into(),
            CType::TextBuilder => "m_rt_tb_new()".into(),
            CType::Range => "(MRange){0, 0, false}".into(),
            CType::Map(_)
            | CType::Set(_)
            | CType::Queue(_)
            | CType::Stack(_)
            | CType::Deque(_)
            | CType::Iterator(_) => "NULL".into(),
        }
    }

    fn bind(&mut self, name: &str, ty: CType) -> String {
        self.counter += 1;
        let c_name = format!("mv_{}_{}", sanitize(name), self.counter);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_string(),
                Local {
                    c_name: c_name.clone(),
                    ty,
                },
            );
        }
        c_name
    }

    fn lookup(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn require_local(&self, name: &str, span: Span) -> Cg<String> {
        self.lookup(name)
            .map(|local| local.c_name.clone())
            .ok_or_else(|| Diagnostic::error("N001", format!("unknown local `{name}`"), span))
    }

    fn local(&self, name: &str, span: Span) -> Cg<String> {
        self.require_local(name, span)
    }

    fn trim_newline(&mut self) {
        if self.out.ends_with('\n') {
            self.out.pop();
        }
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn unsupported(&self, what: &str, span: Span) -> Diagnostic {
        Diagnostic::error(
            "N001",
            format!("the native backend does not support {what} yet"),
            span,
        )
        .with_help(
            "build a fused executable with `morrow build --fused`, which runs the full language",
        )
    }
}

fn substitute_self_type(ty: &TypeExpr, target: &str) -> TypeExpr {
    let kind = match &ty.kind {
        TypeKind::Path { path, args }
            if args.is_empty() && path.len() == 1 && path[0] == "Self" =>
        {
            TypeKind::Path {
                path: vec![target.to_string()],
                args: Vec::new(),
            }
        }
        TypeKind::Path { path, args } => TypeKind::Path {
            path: path.clone(),
            args: args
                .iter()
                .map(|arg| substitute_self_type(arg, target))
                .collect(),
        },
        TypeKind::Read(inner) => TypeKind::Read(Box::new(substitute_self_type(inner, target))),
        TypeKind::Write(inner) => TypeKind::Write(Box::new(substitute_self_type(inner, target))),
        TypeKind::Option(inner) => TypeKind::Option(Box::new(substitute_self_type(inner, target))),
        TypeKind::Array(inner, size) => {
            TypeKind::Array(Box::new(substitute_self_type(inner, target)), *size)
        }
        TypeKind::Slice(inner) => TypeKind::Slice(Box::new(substitute_self_type(inner, target))),
        TypeKind::Map(key, value) => TypeKind::Map(
            Box::new(substitute_self_type(key, target)),
            Box::new(substitute_self_type(value, target)),
        ),
        TypeKind::Tuple(items) => TypeKind::Tuple(
            items
                .iter()
                .map(|item| substitute_self_type(item, target))
                .collect(),
        ),
        other => other.clone(),
    };
    TypeExpr {
        kind,
        span: ty.span,
    }
}

fn c_string_literal(text: &str) -> String {
    let mut output = String::from("\"");
    for byte in text.bytes() {
        match byte {
            b'\\' => output.push_str("\\\\"),
            b'\"' => output.push_str("\\\""),
            b'\n' => output.push_str("\\n"),
            b'\r' => output.push_str("\\r"),
            b'\t' => output.push_str("\\t"),
            0x20..=0x7e => output.push(byte as char),
            other => output.push_str(&format!("\\{other:03o}")),
        }
    }
    output.push('\"');
    output
}

fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

fn c_function_name(name: &str) -> String {
    format!("mfn_{}", sanitize(name))
}

fn record_key(fields: &[(String, Ty)]) -> String {
    fields
        .iter()
        .map(|(name, ty)| format!("{name}:{ty:?}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn tuple_key(elements: &[Ty]) -> String {
    format!("{elements:?}")
}

fn collect_nested_records(this: &mut Codegen<'_>, ty: &Ty, span: Span) -> Cg<()> {
    match ty {
        Ty::Record(fields) => {
            for (_, field_ty) in fields {
                collect_nested_records(this, field_ty, span)?;
            }
        }
        Ty::Tuple(elements) => {
            for element in elements {
                collect_nested_records(this, element, span)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The C struct field name for a Morrow field. The package surface renames
/// Morrow keywords with a trailing underscore (`type` becomes `type_`).
fn c_field_name(name: &str) -> &str {
    if let Some(stem) = name.strip_suffix('_') {
        if matches!(
            stem,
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
        ) {
            return stem;
        }
    }
    name
}

fn c_string(value: &str) -> String {
    let mut out = String::from("\"");
    for byte in value.as_bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(*byte as char),
            _ => out.push_str(&format!("\\{:03o}", byte)),
        }
    }
    out.push('"');
    out
}

/// Runtime prelude for generated C. Every helper is `static`, so one program is
/// one translation unit and there is no name to collide with the C library.
fn program_uses_non_strict_leniency(program: &Program) -> bool {
    if !program.default_leniency.is_strict() {
        return true;
    }
    let Ok(value) = serde_json::to_value(program) else {
        return true;
    };
    fn walk(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(map) => {
                if let (Some(name), Some(args)) = (
                    map.get("name").and_then(serde_json::Value::as_str),
                    map.get("args").and_then(serde_json::Value::as_array),
                ) {
                    if is_leniency_attribute(name) {
                        let args: Vec<String> = args
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_string)
                            .collect();
                        let mut config = LeniencyConfig::default();
                        match config.apply_attribute(name, &args) {
                            Some(Ok(())) if config.is_strict() => {}
                            _ => return true,
                        }
                    }
                }
                map.values().any(walk)
            }
            serde_json::Value::Array(items) => items.iter().any(walk),
            _ => false,
        }
    }
    walk(&value)
}

const RUNTIME_C: &str = concat!(
    include_str!("runtime/core.c"),
    "\n",
    include_str!("runtime/text_ext.c"),
    "\n",
    include_str!("runtime/json_data.c"),
    "\n",
    include_str!("runtime/crypto.c"),
    "\n",
    include_str!("runtime/time.c"),
    "\n",
    include_str!("runtime/fs_io.c"),
    "\n",
    include_str!("runtime/errors.c"),
    "\n",
    include_str!("runtime/collections.c"),
    "\n",
    include_str!("runtime/cli_text.c"),
    "\n",
    include_str!("runtime/ext_lib.c"),
    "\n"
);

include!("codegen_ext.rs");
include!("codegen_ext_data.rs");
include!("codegen_ext_misc.rs");
include!("codegen_ext_methods.rs");
include!("codegen_ext_cli.rs");
include!("codegen_ext_generics.rs");
