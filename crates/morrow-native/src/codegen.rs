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
    /// A growable list of structs; the index refers to `Codegen::structs`.
    StructList(usize),
    /// A unit enum; the index refers to `Codegen::enums`.
    Enum(usize),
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
    closures: Vec<ClosureThunk>,
    closure_counter: usize,
    globals: HashMap<String, GlobalDef>,
    global_inits: Vec<String>,
    enums: Vec<EnumDef>,
    main_enums: HashMap<String, usize>,
    for_mut_lists: Vec<ForMutContext>,
    assets: &'a [(String, Vec<u8>)],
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
        closures: Vec::new(),
        closure_counter: 0,
        globals: HashMap::new(),
        global_inits: Vec::new(),
        enums: Vec::new(),
        main_enums: HashMap::new(),
        for_mut_lists: Vec::new(),
        assets,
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
        self.collect_main(program)?;
        for (index, module) in modules.iter().enumerate() {
            self.collect_module(index, module, &mut pending, &mut externals);
        }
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
        for def in &self.enums {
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
        for index in &self.struct_emit_order() {
            let c_name = &self.structs[*index].c_name;
            out.push_str(&format!("typedef struct {c_name} {c_name};\n"));
        }
        if !self.structs.is_empty() {
            out.push('\n');
        }
        let option_count = self.option_types.borrow().len();
        for id in 0..option_count {
            let inner = self.option_types.borrow()[id];
            let inner_name = self.c_type_name(inner);
            out.push_str(&format!(
                "typedef struct mopt_{id} {{ bool present; {inner_name} *value; }} mopt_{id};\n"
            ));
        }
        if option_count > 0 {
            out.push('\n');
        }
        for index in &self.struct_emit_order() {
            let c_name = &self.structs[*index].c_name;
            out.push_str(&format!(
                "typedef struct {{ size_t len; size_t cap; {c_name} *items; }} mlist_{c_name};\n"
            ));
        }
        if !self.structs.is_empty() {
            out.push('\n');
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
        self.emit_type_helpers(&mut out);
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
        out.push_str("int main(void) {\n");
        if !self.assets.is_empty() {
            out.push_str("    m_assets_prepare();\n");
        }
        out.push_str("    m_globals_init();\n");
        let has_value = self
            .functions
            .get("main")
            .is_some_and(|signature| signature.ret == CType::Int);
        if has_value {
            out.push_str("    (void)mfn_main();\n");
        } else {
            out.push_str("    mfn_main();\n");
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
            CType::Int | CType::Bool | CType::Float | CType::Enum(_) | CType::Pointer => {
                format!("(({left}) == ({right}))")
            }
            CType::Number => format!("m_num_eq(({left}), ({right}))"),
            CType::Text => format!("m_text_eq(({left}), ({right}))"),
            CType::TextList | CType::IntList | CType::StructList(_) => {
                format!("(({left}).len == ({right}).len)")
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

    fn emit_type_helpers(&self, out: &mut String) {
        let option_count = self.option_types.borrow().len();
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
        }
        for index in self.struct_emit_order() {
            let def = &self.structs[index];
            let c_name = def.c_name.clone();
            let fields = def.fields.clone();
            let checks = fields
                .iter()
                .map(|(name, ty)| {
                    self.eq_code(*ty, &format!("left.{name}"), &format!("right.{name}"))
                })
                .collect::<Vec<_>>()
                .join(" && ");
            let equality = if checks.is_empty() {
                "true".into()
            } else {
                checks.replace("!", "!")
            };
            let equality = equality
                .replace("left.", "left.")
                .replace("right.", "right.");
            out.push_str(&format!(
                "static mlist_{c_name} m_list_{c_name}_empty(void) {{\n    mlist_{c_name} list;\n    list.len = 0;\n    list.cap = 0;\n    list.items = NULL;\n    return list;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static void m_list_{c_name}_push(mlist_{c_name} *list, {c_name} item) {{\n    if (list->len == list->cap) {{\n        size_t cap = list->cap ? list->cap * 2 : 8;\n        list->items = ({c_name} *)realloc(list->items, cap * sizeof({c_name}));\n        if (!list->items) {{ fputs(\"morrow: out of memory\\n\", stderr); exit(1); }}\n        list->cap = cap;\n    }}\n    list->items[list->len++] = item;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static void m_list_{c_name}_clear(mlist_{c_name} *list) {{\n    list->len = 0;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static int64_t m_list_{c_name}_remove(mlist_{c_name} *list, {c_name} item) {{\n    for (size_t i = 0; i < list->len; i++) {{\n        {c_name} left = list->items[i];\n        {c_name} right = item;\n        if ({equality}) {{\n            for (size_t j = i; j + 1 < list->len; j++) list->items[j] = list->items[j + 1];\n            list->len--;\n            return (int64_t)i;\n        }}\n    }}\n    return -1;\n}}\n\n"
            ));
            out.push_str(&format!(
                "static {c_name} m_list_{c_name}_get(mlist_{c_name} list, int64_t index) {{\n    if (index < 0 || (size_t)index >= list.len) m_panic(m_text(\"list index out of bounds\"));\n    return list.items[index];\n}}\n\n"
            ));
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

    fn prototype(&self, signature: &FnSig) -> String {
        let params = if signature.params.is_empty() {
            "void".to_string()
        } else {
            signature
                .params
                .iter()
                .map(|ty| self.c_type_name(*ty))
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
            CType::StructList(index) => format!("mlist_{}", self.structs[index].c_name),
            CType::Enum(index) => self.enums[index].c_name.clone(),
        }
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
            Ty::List(inner) => match inner.as_ref() {
                Ty::Text => Ok(CType::TextList),
                Ty::Int => Ok(CType::IntList),
                Ty::Named(name) => {
                    let path: Vec<String> = name.split('.').map(str::to_string).collect();
                    if let Some(index) = self.resolve_struct_in(self.current_module, &path) {
                        Ok(CType::StructList(index))
                    } else {
                        Err(self.unsupported("this collection type in the native backend", span))
                    }
                }
                _ => Err(self.unsupported("this collection type in the native backend", span)),
            },
            Ty::Named(name) => {
                let path: Vec<String> = name.split('.').map(str::to_string).collect();
                if let Some(index) = self.resolve_struct_in(self.current_module, &path) {
                    Ok(CType::Struct(index))
                } else if let Some(ty) = self.resolve_alias_in(self.current_module, &path) {
                    Ok(ty)
                } else if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                    Ok(CType::Enum(index))
                } else {
                    Err(self.unsupported("this value type in the native backend", span))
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
                    CType::Option(_) | CType::StructList(_) => "mffi_result".to_string(),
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
            let mut variants = HashMap::new();
            let mut ok = true;
            for (tag, variant) in decl.variants.iter().enumerate() {
                if !matches!(variant.fields, VariantFields::Unit) {
                    ok = false;
                    break;
                }
                variants.insert(variant.name.clone(), tag as i64);
            }
            if !ok {
                continue;
            }
            let index = self.enums.len();
            self.enums.push(EnumDef {
                name: decl.name.clone(),
                c_name,
                variants,
            });
            if module.is_none() {
                self.main_enums.insert(decl.name.clone(), index);
            }
        }
        Ok(())
    }

    fn collect_main(&mut self, program: &Program) -> Cg<()> {
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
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
                ItemKind::Extend(_) => return Err(self.unsupported("`extend` blocks", item.span)),
                ItemKind::Trait(decl) => {
                    return Err(self.unsupported(&format!("the trait `{}`", decl.name), item.span))
                }
                ItemKind::Unsupported { keyword } => {
                    return Err(self.unsupported(&format!("the `{keyword}` declaration"), item.span))
                }
            }
        }
        Ok(())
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
        if !function.generics.is_empty() {
            return Err(self.unsupported("generic functions", function.span));
        }
        if !function.throws.is_empty() {
            return Err(self.unsupported("throwing functions in the native backend", function.span));
        }
        if !function.requires.is_empty() || !function.ensures.is_empty() {
            return Err(self.unsupported("contracts in the native backend", function.span));
        }
        if function.is_unsafe || function.is_comptime {
            return Err(self.unsupported(
                "`unsafe` or `comptime` functions in the native backend",
                function.span,
            ));
        }
        if function.name == "main" && !function.params.is_empty() {
            return Err(self
                .unsupported("`main` parameters in the native backend", function.span)
                .with_note("`Args`, `Fs` and `Assets` are available in `morrow run`, `morrow vm` and fused builds"));
        }
        let mut params = Vec::new();
        for param in &function.params {
            if param.mode != ParamMode::Value {
                return Err(
                    self.unsupported("view parameters in the native backend", param.ty.span)
                );
            }
            if param.default.is_some() || param.variadic {
                return Err(self.unsupported(
                    "default or variadic parameters in the native backend",
                    param.ty.span,
                ));
            }
            let ty = self.resolve_type_in(module, &param.ty)?;
            if ty == CType::Unit {
                return Err(self.unsupported("`Unit` parameters", param.ty.span));
            }
            params.push(ty);
        }
        let ret = match &function.ret {
            Some(ty) => self.resolve_type_in(module, ty)?,
            None => CType::Unit,
        };
        Ok(FnSig {
            params,
            ret,
            c_name: c_function_name(&function.name),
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

    fn enum_constant(&self, enum_index: usize, variant: &str) -> Option<String> {
        let def = self.enums.get(enum_index)?;
        def.variants
            .contains_key(variant)
            .then(|| format!("{}_{}", def.c_name, sanitize(variant)))
    }

    fn convert_code(&self, code: &str, from: CType, to: CType) -> Cg<String> {
        if from == to {
            return Ok(code.to_string());
        }
        match (from, to) {
            (CType::Int, CType::Number) => Ok(format!("m_num_int({code})")),
            (CType::Float, CType::Number) => Ok(format!("m_num_float({code})")),
            (CType::Number, CType::Int) => Ok(format!("m_num_to_int({code})")),
            (CType::Number, CType::Float) => Ok(format!("m_num_to_float({code})")),
            (CType::Int, CType::Float) => Ok(format!("((double)({code}))")),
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
                "this implicit conversion in the native backend",
                Span::new(0, 0),
            )),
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
                return self.emit_array(items, Some(expected), expr.span);
            }
            _ => {}
        }
        let code = self.expr(expr)?;
        let actual = self.ty(expr)?;
        self.convert_code(&code, actual, expected)
    }

    fn default_code(&mut self, ty: CType) -> Cg<String> {
        Ok(match ty {
            CType::Number => "m_num_int(0)".into(),
            CType::Pointer => "NULL".into(),
            CType::Option(id) => format!("m_opt_{id}_none()"),
            CType::Enum(id) => format!("(({})0)", self.enums[id].c_name),
            CType::StructList(index) => format!("m_list_{}_empty()", self.structs[index].c_name),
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
                    Ok((format!("({base_code}).{name}"), field_ty))
                } else {
                    Err(self.unsupported("field assignment on this value", place.span))
                }
            }
            _ => Err(self.unsupported("this assignment target", place.span)),
        }
    }

    fn lvalue_or_value(&mut self, expr: &Expr) -> Cg<(String, CType)> {
        match &expr.kind {
            ExprKind::Path(_) | ExprKind::Field { .. } => {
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
        match &ty.kind {
            TypeKind::Path { path, args } if args.is_empty() => {
                match path.last().map(String::as_str) {
                    Some("Int") | Some("Integer") => Ok(CType::Int),
                    Some("Float") | Some("Double") => Ok(CType::Float),
                    Some("Bool") | Some("Boolean") => Ok(CType::Bool),
                    Some("Text") | Some("String") => Ok(CType::Text),
                    Some("Number") => Ok(CType::Number),
                    Some("Any") => Ok(CType::Pointer),
                    Some("Unit") => Ok(CType::Unit),
                    Some(_) => {
                        if let Some(index) = self.resolve_struct_in(module, path) {
                            Ok(CType::Struct(index))
                        } else if let Some(ty) = self.resolve_alias_in(module, path) {
                            Ok(ty)
                        } else if let Some(index) = self.resolve_enum_in(module, path) {
                            Ok(CType::Enum(index))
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
                match self.resolve_type_in(module, &args[0])? {
                    CType::Text => Ok(CType::TextList),
                    CType::Int => Ok(CType::IntList),
                    CType::Struct(index) => Ok(CType::StructList(index)),
                    _ => {
                        Err(self
                            .unsupported("this list element type in the native backend", ty.span))
                    }
                }
            }
            TypeKind::Option(inner) => {
                let inner = self.resolve_type_in(module, inner)?;
                Ok(CType::Option(self.option_type(inner)))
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
            TypeKind::Read(inner) | TypeKind::Write(inner) => self
                .resolve_type_in(module, inner)
                .map_err(|_| self.unsupported("view types in the native backend", ty.span)),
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
        for (ty, param) in signature.params.iter().zip(&function.params) {
            let name = self.bind(&param.name, *ty);
            params.push(format!("{} {}", self.c_type_name(*ty), name));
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
            StmtKind::Return(value) => {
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
            StmtKind::Continue { label: None } => self.line("continue;"),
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
                self.emit_scoped_block(body, ret)?;
                self.line("}");
                return Ok(());
            }
            ExprKind::Loop { label, block } => {
                if label.is_some() {
                    return Err(self.unsupported("labelled loops in the native backend", expr.span));
                }
                self.line("for (;;) {");
                self.emit_scoped_block(block, ret)?;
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
            ExprKind::Return(value) => {
                let code = match (value.as_deref(), ret) {
                    (Some(value), CType::Unit) => {
                        let code = self.expr(value)?;
                        Some(format!("(void)({code});"))
                    }
                    (Some(value), _) => Some(format!("return {};", self.coerce_expr(value, ret)?)),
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
                self.line("continue;");
                return Ok(());
            }
            ExprKind::Break { label: Some(_), .. } | ExprKind::Continue { label: Some(_) } => {
                return Err(self.unsupported("labelled loops in the native backend", expr.span))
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
        let PatternKind::Binding { name, sub: None } = &pattern.kind else {
            return Err(self.unsupported("this `for` pattern in the native backend", pattern.span));
        };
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
            self.emit_scoped_block(body, ret)?;
            self.scopes.pop();
            self.line("}");
            return Ok(());
        }
        let iter_ty = self.ty(iter)?;
        let (list_code, item_ty) = match iter_ty {
            CType::StructList(si) => (self.lvalue_code(iter)?.0, CType::Struct(si)),
            CType::TextList => (self.lvalue_code(iter)?.0, CType::Text),
            CType::IntList => (self.lvalue_code(iter)?.0, CType::Int),
            _ => {
                return Err(
                    self.unsupported("iterating over this value in the native backend", iter.span)
                )
            }
        };
        let list_code = match iter_ty {
            CType::StructList(_) | CType::TextList | CType::IntList => match &iter.kind {
                ExprKind::Path(_) | ExprKind::Field { .. } => self.lvalue_code(iter)?.0,
                _ => list_code,
            },
            _ => list_code,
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
            let result = self.emit_scoped_block(body, ret);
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
            self.emit_scoped_block(body, ret)?;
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
        let ty = self.ty(scrutinee)?;
        let CType::Enum(enum_index) = ty else {
            return Err(self.unsupported("`match` on this value in the native backend", span));
        };
        let code = self.expr(scrutinee)?;
        let temp = self.bind("match_value", ty);
        self.line(&format!("{} {temp} = {code};", self.c_type_name(ty)));
        let mut first = true;
        for arm in arms {
            if arm.guard.is_some() {
                return Err(self.unsupported("match guards in the native backend", arm.span));
            }
            let condition = match &arm.pattern.kind {
                PatternKind::Enum { variant, .. } => {
                    let Some(constant) = self.enum_constant(enum_index, variant) else {
                        return Err(self.unsupported(
                            &format!("unknown enum variant `{variant}`"),
                            arm.pattern.span,
                        ));
                    };
                    format!("{temp} == {constant}")
                }
                PatternKind::Wildcard => "true".to_string(),
                _ => {
                    return Err(self.unsupported(
                        "this `match` pattern in the native backend",
                        arm.pattern.span,
                    ))
                }
            };
            if first {
                self.line(&format!("if ({condition}) {{"));
                first = false;
            } else {
                self.line(&format!("}} else if ({condition}) {{"));
            }
            self.indent += 1;
            self.scopes.push(HashMap::new());
            self.defers.push(Vec::new());
            match &arm.body.kind {
                ExprKind::Block(block) => self.emit_block_contents(block, ret)?,
                other
                    if matches!(
                        other,
                        ExprKind::If { .. }
                            | ExprKind::While { .. }
                            | ExprKind::For { .. }
                            | ExprKind::Loop { .. }
                            | ExprKind::Match { .. }
                    ) =>
                {
                    self.expr_statement(&arm.body, ret)?
                }
                _ => {
                    if ret == CType::Unit {
                        self.expr_statement(&arm.body, ret)?;
                    } else {
                        let value = self.coerce_expr(&arm.body, ret)?;
                        self.line(&format!("return {value};"));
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
            ExprKind::Char(_) | ExprKind::Bytes(_) => {
                Err(self.unsupported("`Char` and `Bytes` in the native backend", expr.span))
            }
            ExprKind::Array(items) => self.emit_array(items, None, expr.span),
            ExprKind::Tuple(_) | ExprKind::MapLit(_) => Err(self.unsupported(
                "collection and record literals in the native backend",
                expr.span,
            )),
            ExprKind::Object(fields) => self.struct_literal(fields, None, expr.span),
            ExprKind::Path(path) => self.path_expr(path, expr.span),
            ExprKind::Variant { name, args } => {
                if !args.is_empty() {
                    return Err(
                        self.unsupported("payload enum variants in the native backend", expr.span)
                    );
                }
                let ty = self.ty(expr)?;
                let CType::Enum(enum_index) = ty else {
                    return Err(self.unsupported("this enum variant", expr.span));
                };
                let Some(constant) = self.enum_constant(enum_index, name) else {
                    return Err(self.unsupported(&format!("the enum variant `.{name}`"), expr.span));
                };
                Ok(constant)
            }
            ExprKind::StructLit { fields, .. } => self.struct_literal(fields, None, expr.span),
            ExprKind::Index { base, index } => {
                let index_code = self.expr(index)?;
                match self.ty(base)? {
                    CType::TextList => {
                        let base_code = self.expr(base)?;
                        Ok(format!("m_text_list_get({base_code}, {index_code})"))
                    }
                    CType::IntList => {
                        let base_code = self.expr(base)?;
                        Ok(format!("m_int_list_get({base_code}, {index_code})"))
                    }
                    CType::StructList(si) => {
                        let (base_code, _) = self.lvalue_or_value(base)?;
                        Ok(format!(
                            "m_list_{}_get({base_code}, {index_code})",
                            self.structs[si].c_name
                        ))
                    }
                    _ => Err(self.unsupported("index access in the native backend", expr.span)),
                }
            }
            ExprKind::Field { base, name } => {
                if let ExprKind::Path(path) = &base.kind {
                    if let Some(enum_index) = self.resolve_enum_in(self.current_module, path) {
                        if let Some(constant) = self.enum_constant(enum_index, name) {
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
            ExprKind::GenericCall { .. } => {
                Err(self.unsupported("generic calls in the native backend", expr.span))
            }
            ExprKind::MethodCall {
                receiver,
                name,
                args,
            } => self.method_call(receiver, name, args, expr.span),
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
            ExprKind::Range { .. } => Err(self.unsupported(
                "a range outside a `for` loop in the native backend",
                expr.span,
            )),
            ExprKind::If { .. } => {
                Err(self.unsupported("`if` used as a value in the native backend", expr.span))
            }
            ExprKind::IfLet { .. } => {
                Err(self.unsupported("`if let` in the native backend", expr.span))
            }
            ExprKind::Match { .. } => {
                Err(self.unsupported("`match` in the native backend", expr.span))
            }
            ExprKind::Loop { .. } | ExprKind::While { .. } | ExprKind::For { .. } => {
                Err(self.unsupported("a loop used as a value in the native backend", expr.span))
            }
            ExprKind::Block(_) => {
                Err(self.unsupported("a block expression in the native backend", expr.span))
            }
            ExprKind::Closure { params, body, .. } => {
                let CType::Function(id) = self.ty(expr)? else {
                    return Err(self.unsupported("this closure", expr.span));
                };
                let name = self.register_closure(id, params, body)?;
                Ok(format!(
                    "(MClosure){{ .invoke = (void (*)(void)){name}, .env = NULL }}"
                ))
            }
            ExprKind::Try(_) => Err(self.unsupported("`?` in the native backend", expr.span)),
            ExprKind::Catch { .. } => {
                Err(self.unsupported("`catch` in the native backend", expr.span))
            }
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
        }
    }

    fn register_closure(&mut self, id: usize, params: &[Param], body: &Expr) -> Cg<String> {
        let signature = self.fn_type(id);
        if params.len() != signature.params.len() {
            return Err(Diagnostic::error(
                "N001",
                "closure parameter count does not match its type",
                body.span,
            ));
        }
        let name = format!("mclosure_{}", self.closure_counter);
        self.closure_counter += 1;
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
            self.line("(void)env;");
            self.defers.push(Vec::new());
            let body_result = match &body.kind {
                ExprKind::Block(block) => self.emit_block_contents(block, signature.ret),
                _ => {
                    let value = self.expr(body)?;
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
        });
        Ok(name)
    }

    fn expr_expected(&mut self, expr: &Expr, expected: Option<CType>) -> Cg<String> {
        if let ExprKind::Array(items) = &expr.kind {
            return self.emit_array(items, expected, expr.span);
        }
        self.expr(expr)
    }

    fn emit_array(&mut self, items: &[Expr], expected: Option<CType>, span: Span) -> Cg<String> {
        let ty = match expected {
            Some(CType::TextList) => CType::TextList,
            Some(CType::IntList) => CType::IntList,
            _ => {
                if items.is_empty() {
                    return Err(self.unsupported(
                        "an empty collection without a type annotation in the native backend",
                        span,
                    ));
                }
                let first = self.ty(&items[0])?;
                if first == CType::Text {
                    CType::TextList
                } else if first == CType::Int {
                    CType::IntList
                } else {
                    return Err(self.unsupported(
                        "this collection element type in the native backend",
                        items[0].span,
                    ));
                }
            }
        };
        match ty {
            CType::TextList => {
                let mut codes = Vec::new();
                for item in items {
                    if self.ty(item)? != CType::Text {
                        return Err(self
                            .unsupported("a non-text element in a native string list", item.span));
                    }
                    codes.push(self.expr(item)?);
                }
                if codes.is_empty() {
                    Ok("m_text_list(0, NULL)".into())
                } else {
                    Ok(format!(
                        "m_text_list({}, (MStr *[]){{{}}})",
                        codes.len(),
                        codes.join(", ")
                    ))
                }
            }
            CType::IntList => {
                let mut codes = Vec::new();
                for item in items {
                    if self.ty(item)? != CType::Int {
                        return Err(self.unsupported(
                            "a non-integer element in a native integer list",
                            item.span,
                        ));
                    }
                    codes.push(self.expr(item)?);
                }
                if codes.is_empty() {
                    Ok("m_int_list(0, NULL)".into())
                } else {
                    Ok(format!(
                        "m_int_list({}, (int64_t[]){{{}}})",
                        codes.len(),
                        codes.join(", ")
                    ))
                }
            }
            _ => unreachable!(),
        }
    }

    fn method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let receiver_ty = self.ty(receiver)?;
        match receiver_ty {
            CType::StructList(si) => {
                let c_name = self.structs[si].c_name.clone();
                let recv_code = self.expr(receiver)?;
                let recv_lvalue = match &receiver.kind {
                    ExprKind::Path(_) | ExprKind::Field { .. } => self.lvalue_code(receiver)?.0,
                    _ => recv_code.clone(),
                };
                match name {
                    "len" => Ok(format!("((int64_t)({recv_code}).len)")),
                    "isEmpty" => Ok(format!("(({recv_code}).len == 0)")),
                    "add" | "push" => {
                        if args.len() != 1 {
                            return Err(self.unsupported("a list `add` without one argument", span));
                        }
                        let value = self.coerce_expr(&args[0].value, CType::Struct(si))?;
                        Ok(format!("m_list_{c_name}_push(&({recv_lvalue}), {value})"))
                    }
                    "clear" => Ok(format!("m_list_{c_name}_clear(&({recv_lvalue}))")),
                    "remove" => {
                        if args.len() != 1 {
                            return Err(
                                self.unsupported("a list `remove` without one argument", span)
                            );
                        }
                        let value = self.coerce_expr(&args[0].value, CType::Struct(si))?;
                        let call = format!("m_list_{c_name}_remove(&({recv_lvalue}), {value})");
                        if let Some(context) = self
                            .for_mut_lists
                            .iter()
                            .find(|context| context.list_code == recv_lvalue)
                            .cloned()
                        {
                            Ok(format!(
                                "({} = true, {call}, (void)0)",
                                context.removed_flag
                            ))
                        } else {
                            Ok(format!("({call}, (void)0)"))
                        }
                    }
                    _ => Err(self.unsupported("this list method in the native backend", span)),
                }
            }
            CType::TextList | CType::IntList => {
                if !args.is_empty() {
                    return Err(
                        self.unsupported("method calls with arguments in the native backend", span)
                    );
                }
                let code = self.expr(receiver)?;
                match (receiver_ty, name) {
                    (CType::TextList, "len") | (CType::IntList, "len") => {
                        Ok(format!("((int64_t)({code}).len)"))
                    }
                    (CType::TextList, "isEmpty") | (CType::IntList, "isEmpty") => {
                        Ok(format!("(({code}).len == 0)"))
                    }
                    _ => Err(self.unsupported("method calls in the native backend", span)),
                }
            }
            _ => Err(self.unsupported("method calls in the native backend", span)),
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
                    if spec.is_some() {
                        return Err(
                            self.unsupported("a format specifier in interpolation", expr.span)
                        );
                    }
                    let value = self.expr(expr)?;
                    match self.ty(expr)? {
                        CType::Text => value,
                        CType::Int => format!("m_text_of_int({value})"),
                        CType::Float => format!("m_text_of_float({value})"),
                        CType::Bool => format!("m_text_of_bool({value})"),
                        CType::Number => format!("m_text_of_num({value})"),
                        CType::Unit
                        | CType::Struct(_)
                        | CType::TextList
                        | CType::IntList
                        | CType::StructList(_)
                        | CType::Option(_)
                        | CType::Enum(_)
                        | CType::Pointer
                        | CType::Function(_) => {
                            return Err(self.unsupported("interpolating this value", expr.span))
                        }
                    }
                }
            };
            code = format!("m_concat({code}, {piece})");
        }
        Ok(code)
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
        if path.len() >= 2 {
            let enum_path = &path[..path.len() - 1];
            let variant = path.last().map(String::as_str).unwrap_or("");
            if let Some(enum_index) = self.resolve_enum_in(self.current_module, enum_path) {
                if let Some(constant) = self.enum_constant(enum_index, variant) {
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
        if path.len() == 3 && path[0] == "std" && path[1] == "math" {
            if let Some(code) = self.call_math(&path[2], args, expr.span)? {
                return Ok(code);
            }
            return self.call_user(&path, args, expr);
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
                let function = match (name.as_str(), ty) {
                    ("print", CType::Text) => "m_print_text",
                    ("print", CType::Int) => "m_print_int",
                    ("print", CType::Float) => "m_print_float",
                    ("print", CType::Bool) => "m_print_bool",
                    ("print", CType::Number) => "m_print_num",
                    ("eprintln", CType::Text) => "m_eprint_text",
                    ("eprintln", CType::Int) => "m_eprint_int",
                    ("eprintln", CType::Float) => "m_eprint_float",
                    ("eprintln", CType::Bool) => "m_eprint_bool",
                    ("eprintln", CType::Number) => "m_eprint_num",
                    _ => {
                        return Err(self.unsupported(
                            "printing this value type in the native backend",
                            args[0].value.span,
                        ))
                    }
                };
                Ok(format!("{function}({value})"))
            }
            "input" | "readLine" | "readAll" | "write" | "writeln" | "println" | "eprint"
            | "flush" => {
                return Err(self.unsupported("`std.io` input and formatted output", expr.span))
            }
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
            "sqrt" | "cbrt" | "pow" | "exp" | "ln" | "log2" | "log10" | "sin" | "cos" | "tan"
            | "asin" | "acos" | "atan" | "atan2" | "sinh" | "cosh" | "tanh" | "floor" | "ceil"
            | "round" | "trunc" | "hypot" | "sign" | "lerp" | "inverseLerp" | "remap"
            | "smoothstep" | "degrees" | "radians" | "random" | "randomRange" | "randomNormal"
            | "randomGaussian" | "noise" | "noise2" | "perlin" | "perlin2" | "fbm" | "fbm1" => {
                Some(CType::Float)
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

    fn call_user(&mut self, path: &[String], args: &[Arg], expr: &Expr) -> Cg<String> {
        let label = path.join(".");
        if path.len() == 1 {
            if let Some(local) = self.lookup(&path[0]).cloned() {
                if let CType::Function(id) = local.ty {
                    return self.call_closure_value(&local.c_name, id, args, expr);
                }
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
        if args.len() != signature.params.len() {
            return Err(Diagnostic::error(
                "N001",
                format!(
                    "`{label}` takes {} argument(s), found {}",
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
        Ok(match self.ty(expr)? {
            CType::Text => code,
            CType::Int => format!("m_text_of_int({code})"),
            CType::Float => format!("m_text_of_float({code})"),
            CType::Bool => format!("m_text_of_bool({code})"),
            CType::Number => format!("m_text_of_num({code})"),
            CType::Unit
            | CType::Struct(_)
            | CType::TextList
            | CType::IntList
            | CType::StructList(_)
            | CType::Option(_)
            | CType::Enum(_)
            | CType::Pointer
            | CType::Function(_) => return Err(self.unsupported("this value as text", expr.span)),
        })
    }

    fn binary(&mut self, op: BinOp, left: &Expr, right: &Expr, span: Span) -> Cg<String> {
        let mut left_code = self.expr(left)?;
        let mut right_code = self.expr(right)?;
        let mut left_ty = self.ty(left)?;
        let mut right_ty = self.ty(right)?;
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
                            return Ok(CType::Enum(enum_index));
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
                            return Ok(CType::Enum(enum_index));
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
            ExprKind::StructLit { path, .. } => self
                .resolve_struct_in(self.current_module, path)
                .map(CType::Struct),
            ExprKind::Object(fields) => {
                let _ = fields;
                None
            }
            ExprKind::Array(items) => {
                if let Some(first) = items.first() {
                    match self.ty(first) {
                        Ok(CType::Text) => Some(CType::TextList),
                        Ok(CType::Int) => Some(CType::IntList),
                        Ok(CType::Struct(index)) => Some(CType::StructList(index)),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            ExprKind::Variant { name, .. } => match self.types.get(&expr.span.start) {
                Some(Ty::Named(type_name)) => {
                    let path: Vec<String> = type_name.split('.').map(str::to_string).collect();
                    if let Some(index) = self.resolve_enum_in(self.current_module, &path) {
                        if self.enum_constant(index, name).is_some() {
                            Some(CType::Enum(index))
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
                    "print" | "eprintln" | "panic" | "assert" => Some(CType::Unit),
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
                        None
                    }
                },
                Some(path) if path.len() == 3 && path[0] == "std" && path[1] == "math" => {
                    self.math_call_type(&path[2], args)
                }
                Some(path) => self.resolve_function(&path).map(|signature| signature.ret),
                None => None,
            },
            ExprKind::MethodCall { name, .. } => match name.as_str() {
                "len" => Some(CType::Int),
                "isEmpty" => Some(CType::Bool),
                "add" | "push" | "clear" | "remove" => Some(CType::Unit),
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
            ExprKind::Index { base, .. } => match self.ty(base) {
                Ok(CType::TextList) => Some(CType::Text),
                Ok(CType::IntList) => Some(CType::Int),
                Ok(CType::StructList(si)) => Some(CType::Struct(si)),
                _ => None,
            },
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
            CType::StructList(index) => format!("m_list_{}_empty()", self.structs[index].c_name),
            CType::Enum(index) => format!("(({})0)", self.enums[index].c_name),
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

const RUNTIME_C: &str = r#"/* Morrow native runtime (generated) */
#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <direct.h>
#include <io.h>
#include <process.h>
#else
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>
#endif

typedef struct MStr {
    char *data;
    size_t len;
} MStr;

static MStr *m_text_n(const char *data, size_t len) {
    MStr *text = (MStr *)malloc(sizeof(MStr));
    if (!text) { fputs("morrow: out of memory\n", stderr); exit(1); }
    text->data = (char *)malloc(len + 1);
    if (!text->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
    if (len) memcpy(text->data, data, len);
    text->data[len] = '\0';
    text->len = len;
    return text;
}

static MStr *m_text(const char *literal) {
    return m_text_n(literal, strlen(literal));
}

static MStr *m_ffi_text(const char *text) {
    if (!text) return m_text("");
    return m_text_n(text, strlen(text));
}

typedef struct MClosure {
    void (*invoke)(void);
    void *env;
} MClosure;

typedef struct MStrList {
    size_t len;
    MStr **items;
    /* Original C array when this value came from C; NULL for a Morrow list. */
    char **native;
} MStrList;

typedef struct MIntList {
    size_t len;
    int64_t *items;
} MIntList;

static void m_panic(MStr *message);

static MStrList m_text_list(size_t len, MStr **items) {
    MStrList list;
    list.len = len;
    list.native = NULL;
    list.items = NULL;
    if (len) {
        list.items = (MStr **)malloc(len * sizeof(MStr *));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        memcpy(list.items, items, len * sizeof(MStr *));
    }
    return list;
}

static MStrList m_ffi_text_list(char **native, size_t len) {
    MStrList list;
    list.len = len;
    list.native = native;
    list.items = NULL;
    if (len) {
        list.items = (MStr **)malloc(len * sizeof(MStr *));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < len; i++) {
            list.items[i] = m_ffi_text(native ? native[i] : NULL);
        }
    }
    return list;
}

static MStrList m_ffi_text_list_scan(char **native) {
    size_t len = 0;
    if (native) {
        while (native[len]) len++;
    }
    return m_ffi_text_list(native, len);
}

static char **m_ffi_text_list_to_c(MStrList list) {
    if (list.native) return list.native;
    if (!list.len) return NULL;
    char **out = (char **)malloc(list.len * sizeof(char *));
    if (!out) { fputs("morrow: out of memory\n", stderr); exit(1); }
    for (size_t i = 0; i < list.len; i++) {
        out[i] = list.items[i] ? list.items[i]->data : NULL;
    }
    return out;
}

static void m_ffi_text_list_free(char **out, MStrList list) {
    if (out && out != list.native) free(out);
}

static MIntList m_int_list(size_t len, int64_t *items) {
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        memcpy(list.items, items, len * sizeof(int64_t));
    }
    return list;
}

static MIntList m_ffi_int_list_scan(int *native) {
    size_t len = 0;
    if (native) {
        while (native[len]) len++;
    }
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < len; i++) list.items[i] = (int64_t)native[i];
    }
    return list;
}

static int *m_ffi_int_list_to_c(MIntList list) {
    if (!list.len) return NULL;
    int *out = (int *)malloc(list.len * sizeof(int));
    if (!out) { fputs("morrow: out of memory\n", stderr); exit(1); }
    for (size_t i = 0; i < list.len; i++) out[i] = (int)list.items[i];
    return out;
}

static void m_ffi_int_list_sync_free(int *out, MIntList list) {
    if (!out) return;
    for (size_t i = 0; i < list.len; i++) list.items[i] = (int64_t)out[i];
    free(out);
}

static MStr *m_text_list_get(MStrList list, int64_t index) {
    if (index < 0 || (size_t)index >= list.len) m_panic(m_text("list index out of bounds"));
    return list.items[index];
}

static int64_t m_int_list_get(MIntList list, int64_t index) {
    if (index < 0 || (size_t)index >= list.len) m_panic(m_text("list index out of bounds"));
    return list.items[index];
}

static MStr *m_concat(MStr *left, MStr *right) {
    MStr *text = (MStr *)malloc(sizeof(MStr));
    if (!text) { fputs("morrow: out of memory\n", stderr); exit(1); }
    text->len = left->len + right->len;
    text->data = (char *)malloc(text->len + 1);
    if (!text->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
    if (left->len) memcpy(text->data, left->data, left->len);
    if (right->len) memcpy(text->data + left->len, right->data, right->len);
    text->data[text->len] = '\0';
    return text;
}

static bool m_text_eq(MStr *left, MStr *right) {
    return left->len == right->len && (left->len == 0 || memcmp(left->data, right->data, left->len) == 0);
}

static bool m_text_lt(MStr *left, MStr *right) {
    size_t shared = left->len < right->len ? left->len : right->len;
    int order = shared ? memcmp(left->data, right->data, shared) : 0;
    if (order != 0) return order < 0;
    return left->len < right->len;
}

static void m_panic(MStr *message);

static int64_t m_add_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_add_overflow(a, b, &result)) m_panic(m_text("integer overflow in `+`"));
    return result;
}

static int64_t m_sub_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_sub_overflow(a, b, &result)) m_panic(m_text("integer overflow in `-`"));
    return result;
}

static int64_t m_mul_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_mul_overflow(a, b, &result)) m_panic(m_text("integer overflow in `*`"));
    return result;
}

static int64_t m_div_int(int64_t a, int64_t b) {
    if (b == 0) m_panic(m_text("integer division by zero"));
    if (a == INT64_MIN && b == -1) m_panic(m_text("integer overflow in `/`"));
    return a / b;
}

static int64_t m_rem_int(int64_t a, int64_t b) {
    if (b == 0) m_panic(m_text("integer remainder by zero"));
    if (a == INT64_MIN && b == -1) m_panic(m_text("integer overflow in `%`"));
    return a % b;
}

static int64_t m_neg_int(int64_t value) {
    if (value == INT64_MIN) m_panic(m_text("integer overflow in unary `-`"));
    return -value;
}

static MStr *m_text_of_int(int64_t value) {
    char buffer[32];
    snprintf(buffer, sizeof buffer, "%" PRId64, value);
    return m_text(buffer);
}

static MStr *m_text_of_bool(bool value) {
    return m_text(value ? "true" : "false");
}

/* Match Morrow's `Float` display: the shortest decimal that round-trips, never
   in exponent form, and with `.0` on whole values. C's `%g` finds the shortest
   significant digits; this expands them into plain decimal notation. */
static MStr *m_text_of_float(double value) {
    char buffer[1024];
    if (isnan(value)) return m_text("NaN");
    if (isinf(value)) return m_text(signbit(value) ? "-inf" : "inf");
    /* The interpreter prints whole floats with one fixed decimal, which is the
       exact binary value, not the shortest round-trip. */
    if (value == trunc(value)) {
        snprintf(buffer, sizeof buffer, "%.1f", value);
        return m_text(buffer);
    }
    for (int precision = 1; precision <= 17; precision++) {
        snprintf(buffer, sizeof buffer, "%.*g", precision, value);
        char *end = NULL;
        double round_trip = strtod(buffer, &end);
        if (end && *end == '\0' && round_trip == value) break;
    }
    char digits[32];
    int count = 0;
    int negative = 0;
    int exponent = 0;
    int integer_digits = 0;
    const char *cursor = buffer;
    if (*cursor == '-') { negative = 1; cursor++; }
    const char *exponent_at = strchr(cursor, 'e');
    if (!exponent_at) exponent_at = strchr(cursor, 'E');
    const char *end_of_digits = exponent_at ? exponent_at : cursor + strlen(cursor);
    const char *dot = strchr(cursor, '.');
    integer_digits = dot && dot < end_of_digits
        ? (int)(dot - cursor)
        : (int)(end_of_digits - cursor);
    for (const char *scan = cursor; scan < end_of_digits; scan++) {
        if (*scan >= '0' && *scan <= '9' && count < 31) digits[count++] = *scan;
    }
    if (exponent_at) exponent = atoi(exponent_at + 1);
    int point = integer_digits + exponent;
    char out[1024];
    int length = 0;
    if (negative) out[length++] = '-';
    if (point <= 0) {
        out[length++] = '0';
        out[length++] = '.';
        for (int i = 0; i < -point; i++) out[length++] = '0';
        for (int i = 0; i < count; i++) out[length++] = digits[i];
    } else if (point >= count) {
        for (int i = 0; i < count; i++) out[length++] = digits[i];
        for (int i = count; i < point; i++) out[length++] = '0';
        out[length++] = '.';
        out[length++] = '0';
    } else {
        for (int i = 0; i < point; i++) out[length++] = digits[i];
        out[length++] = '.';
        for (int i = point; i < count; i++) out[length++] = digits[i];
    }
    out[length] = '\0';
    return m_text_n(out, (size_t)length);
}

typedef struct MNum {
    bool is_float;
    int64_t i;
    double f;
} MNum;

static MNum m_num_int(int64_t value) {
    MNum result;
    result.is_float = false;
    result.i = value;
    result.f = (double)value;
    return result;
}

static MNum m_num_float(double value) {
    MNum result;
    result.is_float = true;
    result.i = 0;
    result.f = value;
    return result;
}

static double m_num_as_float(MNum value) {
    return value.is_float ? value.f : (double)value.i;
}

static int64_t m_num_to_int(MNum value) {
    return value.is_float ? (int64_t)value.f : value.i;
}

static double m_num_to_float(MNum value) {
    return m_num_as_float(value);
}

static MNum m_num_add(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) + m_num_as_float(b));
    return m_num_int(m_add_int(a.i, b.i));
}

static MNum m_num_sub(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) - m_num_as_float(b));
    return m_num_int(m_sub_int(a.i, b.i));
}

static MNum m_num_mul(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) * m_num_as_float(b));
    return m_num_int(m_mul_int(a.i, b.i));
}

static MNum m_num_div(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) / m_num_as_float(b));
    return m_num_int(m_div_int(a.i, b.i));
}

static MNum m_num_rem(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(fmod(m_num_as_float(a), m_num_as_float(b)));
    return m_num_int(m_rem_int(a.i, b.i));
}

static MNum m_num_neg(MNum a) {
    if (a.is_float) return m_num_float(-a.f);
    return m_num_int(m_neg_int(a.i));
}

static int m_num_cmp(MNum a, MNum b) {
    if (!a.is_float && !b.is_float) return a.i < b.i ? -1 : (a.i > b.i ? 1 : 0);
    double x = m_num_as_float(a);
    double y = m_num_as_float(b);
    return x < y ? -1 : (x > y ? 1 : 0);
}

static bool m_num_eq(MNum a, MNum b) {
    if (!a.is_float && !b.is_float) return a.i == b.i;
    return m_num_as_float(a) == m_num_as_float(b);
}

static MStr *m_text_of_num(MNum value) {
    return value.is_float ? m_text_of_float(value.f) : m_text_of_int(value.i);
}

static void m_print_text(MStr *text);
static void m_eprint_text(MStr *text);

static void m_print_num(MNum value) {
    m_print_text(m_text_of_num(value));
}

static void m_eprint_num(MNum value) {
    m_eprint_text(m_text_of_num(value));
}

static void m_print_text(MStr *text) {
    if (text->len) fwrite(text->data, 1, text->len, stdout);
    fputc('\n', stdout);
}

static void m_print_int(int64_t value) {
    printf("%" PRId64 "\n", value);
}

static void m_print_bool(bool value) {
    fputs(value ? "true\n" : "false\n", stdout);
}

static void m_print_float(double value) {
    m_print_text(m_text_of_float(value));
}

static void m_eprint_text(MStr *text) {
    if (text->len) fwrite(text->data, 1, text->len, stderr);
    fputc('\n', stderr);
}

static void m_eprint_int(int64_t value) {
    fprintf(stderr, "%" PRId64 "\n", value);
}

static void m_eprint_bool(bool value) {
    fputs(value ? "true\n" : "false\n", stderr);
}

static void m_eprint_float(double value) {
    m_eprint_text(m_text_of_float(value));
}

static void m_panic(MStr *message) {
    fflush(stdout);
    fprintf(stderr, "panic: %s\n", message->data);
    exit(101);
}

static void m_assert(bool condition, MStr *message) {
    if (!condition) m_panic(message);
}

/* std.math helpers: mirrored by crates/morrow-interpreter/src/host_math.rs. */
static uint64_t m_math_rng_state = 0;
static bool m_math_rng_ready = false;
static uint64_t m_math_mix64(uint64_t value) {
    value = (value ^ (value >> 30)) * 0xBF58476D1CE4E5B9ULL;
    value = (value ^ (value >> 27)) * 0x94D049BB133111EBULL;
    return value ^ (value >> 31);
}
static uint64_t m_math_fresh_seed(void) {
    struct timespec ts;
    if (timespec_get(&ts, TIME_UTC) == 0) {
        ts.tv_sec = time(NULL);
        ts.tv_nsec = 0;
    }
    uint64_t nanos = (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
#ifdef _WIN32
    uint64_t pid = (uint64_t)_getpid();
#else
    uint64_t pid = (uint64_t)getpid();
#endif
    uint8_t marker = 0;
    return m_math_mix64(nanos ^ (pid * 0x9E3779B97F4A7C15ULL) ^ (uint64_t)(uintptr_t)&marker);
}
static uint64_t m_math_hash1(int64_t index) {
    return m_math_mix64(((uint64_t)index * 0x9E3779B97F4A7C15ULL) ^ 0x6A09E667F3BCC908ULL);
}
static uint64_t m_math_hash2(int64_t x, int64_t y) {
    return m_math_mix64(((uint64_t)x * 0x9E3779B97F4A7C15ULL) ^ ((uint64_t)y * 0xC2B2AE3D27D4EB4FULL) ^ 0x6A09E667F3BCC908ULL);
}
static double m_math_hash_unit(uint64_t hash) {
    return (double)(hash >> 11) * (1.0 / 9007199254740992.0);
}
static double m_math_fade(double t) { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
static double m_math_lerp(double a, double b, double t) { return a + (b - a) * t; }
static double m_math_inverse_lerp(double a, double b, double value) {
    double range = b - a;
    return range == 0.0 ? 0.0 : (value - a) / range;
}
static double m_math_clamp(double value, double min, double max) {
    return value < min ? min : (value > max ? max : value);
}
static double m_math_sign(double x) {
    return x > 0.0 ? 1.0 : (x < 0.0 ? -1.0 : x);
}
static double m_math_smoothstep(double edge0, double edge1, double x) {
    double t = m_math_clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
static double m_math_remap(double value, double in_min, double in_max, double out_min, double out_max) {
    return m_math_lerp(out_min, out_max, m_math_inverse_lerp(in_min, in_max, value));
}
static double m_math_noise(double x) {
    double base = floor(x);
    int64_t ix = (int64_t)base;
    double fx = x - base;
    double a = m_math_hash_unit(m_math_hash1(ix));
    double b = m_math_hash_unit(m_math_hash1(ix + 1));
    return m_math_lerp(a, b, m_math_fade(fx));
}
static double m_math_noise2(double x, double y) {
    double bx = floor(x);
    double by = floor(y);
    int64_t ix = (int64_t)bx;
    int64_t iy = (int64_t)by;
    double fx = x - bx;
    double fy = y - by;
    double a = m_math_hash_unit(m_math_hash2(ix, iy));
    double b = m_math_hash_unit(m_math_hash2(ix + 1, iy));
    double c = m_math_hash_unit(m_math_hash2(ix, iy + 1));
    double d = m_math_hash_unit(m_math_hash2(ix + 1, iy + 1));
    return m_math_lerp(m_math_lerp(a, b, m_math_fade(fx)), m_math_lerp(c, d, m_math_fade(fx)), m_math_fade(fy));
}
static double m_math_perlin(double x) {
    double base = floor(x);
    int64_t ix = (int64_t)base;
    double fx = x - base;
    double g0 = (m_math_hash1(ix) & 1) == 0 ? 1.0 : -1.0;
    double g1 = (m_math_hash1(ix + 1) & 1) == 0 ? 1.0 : -1.0;
    double a = g0 * fx;
    double b = g1 * (fx - 1.0);
    return m_math_lerp(a, b, m_math_fade(fx));
}
static void m_math_gradient(uint64_t index, double *gx, double *gy) {
    const double s = 0.7071067811865476;
    switch (index & 7) {
        case 0: *gx = 1.0; *gy = 0.0; break;
        case 1: *gx = s; *gy = s; break;
        case 2: *gx = 0.0; *gy = 1.0; break;
        case 3: *gx = -s; *gy = s; break;
        case 4: *gx = -1.0; *gy = 0.0; break;
        case 5: *gx = -s; *gy = -s; break;
        case 6: *gx = 0.0; *gy = -1.0; break;
        default: *gx = s; *gy = -s; break;
    }
}
static double m_math_perlin2(double x, double y) {
    double bx = floor(x);
    double by = floor(y);
    int64_t ix = (int64_t)bx;
    int64_t iy = (int64_t)by;
    double fx = x - bx;
    double fy = y - by;
    double gx00, gy00, gx10, gy10, gx01, gy01, gx11, gy11;
    m_math_gradient(m_math_hash2(ix, iy), &gx00, &gy00);
    m_math_gradient(m_math_hash2(ix + 1, iy), &gx10, &gy10);
    m_math_gradient(m_math_hash2(ix, iy + 1), &gx01, &gy01);
    m_math_gradient(m_math_hash2(ix + 1, iy + 1), &gx11, &gy11);
    double n00 = gx00 * fx + gy00 * fy;
    double n10 = gx10 * (fx - 1.0) + gy10 * fy;
    double n01 = gx01 * fx + gy01 * (fy - 1.0);
    double n11 = gx11 * (fx - 1.0) + gy11 * (fy - 1.0);
    double nx0 = m_math_lerp(n00, n10, m_math_fade(fx));
    double nx1 = m_math_lerp(n01, n11, m_math_fade(fx));
    return m_math_lerp(nx0, nx1, m_math_fade(fy)) * 1.4142135623730951;
}
static double m_math_fbm(double x, double y, int64_t octaves) {
    if (octaves < 1 || octaves > 16) m_panic(m_text("fbm: octaves must be between 1 and 16"));
    double total = 0.0, amplitude = 1.0, normal = 0.0, frequency = 1.0;
    for (int64_t index = 0; index < octaves; index++) {
        total += m_math_noise2(x * frequency + (double)index * 17.0, y * frequency - (double)index * 13.0) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return total / normal;
}
static double m_math_fbm1(double x, int64_t octaves) {
    if (octaves < 1 || octaves > 16) m_panic(m_text("fbm: octaves must be between 1 and 16"));
    double total = 0.0, amplitude = 1.0, normal = 0.0, frequency = 1.0;
    for (int64_t index = 0; index < octaves; index++) {
        total += m_math_noise(x * frequency + (double)index * 17.0) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return total / normal;
}
static void m_math_seed(int64_t value) {
    m_math_rng_state = (uint64_t)value;
    m_math_rng_ready = true;
}
static uint64_t m_math_next(void) {
    if (!m_math_rng_ready) {
        m_math_rng_state = m_math_fresh_seed();
        m_math_rng_ready = true;
    }
    m_math_rng_state += 0x9E3779B97F4A7C15ULL;
    return m_math_mix64(m_math_rng_state);
}
static double m_math_random(void) {
    return (double)(m_math_next() >> 11) * (1.0 / 9007199254740992.0);
}
static double m_math_random_range(double min, double max) {
    if (min > max) m_panic(m_text("randomRange: min must not be greater than max"));
    return min + m_math_random() * (max - min);
}
static int64_t m_math_random_int(int64_t min, int64_t max) {
    if (min > max) m_panic(m_text("randomInt: min must not be greater than max"));
    uint64_t span = (uint64_t)max - (uint64_t)min + 1;
    uint64_t next = m_math_next();
    uint64_t offset = span == 0 ? next : next % span;
    return (int64_t)((uint64_t)min + offset);
}
static bool m_math_random_bool(void) { return (m_math_next() & 1) != 0; }
static double m_math_random_gaussian(void) {
    double u1 = 1.0 - m_math_random();
    double u2 = m_math_random();
    return sqrt(-2.0 * log(u1)) * cos(6.283185307179586 * u2);
}
static double m_math_random_normal(double mean, double stddev) {
    return mean + stddev * m_math_random_gaussian();
}
static int64_t m_math_abs_i(int64_t value) {
    if (value == INT64_MIN) m_panic(m_text("math.abs: result overflows Int"));
    return value < 0 ? -value : value;
}
static int64_t m_math_min_i(int64_t a, int64_t b) { return a < b ? a : b; }
static int64_t m_math_max_i(int64_t a, int64_t b) { return a > b ? a : b; }
static int64_t m_math_clamp_i(int64_t value, int64_t min, int64_t max) {
    return value < min ? min : (value > max ? max : value);
}
static int64_t m_math_gcd(int64_t a, int64_t b) {
    uint64_t x = a < 0 ? (uint64_t)(-(a + 1)) + 1 : (uint64_t)a;
    uint64_t y = b < 0 ? (uint64_t)(-(b + 1)) + 1 : (uint64_t)b;
    while (y != 0) {
        uint64_t rest = x % y;
        x = y;
        y = rest;
    }
    if (x > (uint64_t)INT64_MAX) m_panic(m_text("gcd: result overflows Int"));
    return (int64_t)x;
}
static int64_t m_math_lcm(int64_t a, int64_t b) {
    if (a == 0 || b == 0) return 0;
    uint64_t a_abs = a < 0 ? (uint64_t)(-(a + 1)) + 1 : (uint64_t)a;
    uint64_t b_abs = b < 0 ? (uint64_t)(-(b + 1)) + 1 : (uint64_t)b;
    uint64_t divisor = (uint64_t)m_math_gcd(a, b);
    unsigned __int128 result = (unsigned __int128)(a_abs / divisor) * (unsigned __int128)b_abs;
    if (result > (unsigned __int128)INT64_MAX) m_panic(m_text("lcm: result overflows Int"));
    return (int64_t)result;
}
static bool m_math_is_prime(int64_t n) {
    if (n < 2) return false;
    if (n < 4) return true;
    if (n % 2 == 0 || n % 3 == 0) return false;
    for (int64_t factor = 5; factor <= n / factor; factor += 6) {
        if (n % factor == 0 || n % (factor + 2) == 0) return false;
    }
    return true;
}
static int64_t m_math_factorial(int64_t n) {
    if (n < 0 || n > 20) m_panic(m_text("factorial: argument must be between 0 and 20"));
    int64_t result = 1;
    for (int64_t value = 2; value <= n; value++) result *= value;
    return result;
}
"#;
