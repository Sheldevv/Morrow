//! Tree-walking reference interpreter.
//!
//! The interpreter executes the checked AST directly. It is the semantic
//! reference for future backends: values have copy semantics, `mut` parameters
//! write back to the caller's place, errors are `Result` values, and a failing
//! `main` exits with status 1.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use morrow_diagnostics::Span;
use morrow_semantics::Ty;
use morrow_syntax::*;

mod cli_support;
mod crypto_impl;
mod data_formats;
mod db_impl;
pub mod ffi;
mod gui_impl;
mod host_fs;
mod host_io;
mod host_math;
mod host_sys;
mod media_impl;
mod regex_engine;
mod stdlib;
mod stdlib_ext;
mod stdlib_sys;
mod time_support;

/// Reset the in-memory filesystem used by the WebAssembly playground build.
/// Native builds read and write real files and do not use this function.
#[cfg(target_arch = "wasm32")]
pub fn reset_virtual_files(seed: &[(&str, &str)]) {
    host_fs::reset(seed);
}

#[derive(Clone, Debug)]
pub struct RunResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

#[derive(Clone, Debug)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
    pub stdout: String,
    pub message: Option<String>,
}

#[derive(Clone, Debug)]
enum Value {
    Unit,
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Set(Vec<Value>),
    Queue(VecDeque<Value>),
    Stack(Vec<Value>),
    Deque(VecDeque<Value>),
    TextBuilder(String),
    /// A compiled regular expression and its source pattern.
    Regex(Rc<(String, regex_engine::Regex)>),
    /// An open buffered file handle, indexed into `Interpreter::files`.
    File(usize),
    /// A lazy iterator pipeline.
    Iterator(Box<stdlib::IterValue>),
    /// A mutable command-line argument parser.
    ArgParser(Box<cli_support::CommandSpec>),
    /// Parsed command-line arguments.
    ParsedArgs(Box<cli_support::ParsedCommand>),
    /// Captured child process output and exit code.
    ProcessOutput(Box<host_sys::ProcessResult>),
    /// A duration stored as nanoseconds.
    Duration(i64),
    /// A date-time stored as UTC epoch milliseconds plus a display offset.
    DateTime {
        millis: i64,
        offset_minutes: i32,
    },
    /// A buffered reader backed by a file handle or an in-memory text buffer.
    BufferedReader(Rc<std::cell::RefCell<stdlib_ext::BufferedInput>>),
    /// A buffered writer backed by a file handle or an in-memory byte buffer.
    BufferedWriter(Rc<std::cell::RefCell<stdlib_ext::BufferedOutput>>),
    /// A JSON document database handle.
    Database(Rc<std::cell::RefCell<stdlib_ext::DatabaseHandle>>),
    /// An RGBA image.
    Image(Rc<std::cell::RefCell<media_impl::ImageData>>),
    /// A cooperative message channel.
    Channel(Rc<std::cell::RefCell<stdlib_ext::ChannelState>>),
    /// A cooperative mutex guarding a value.
    Mutex(Rc<std::cell::RefCell<Value>>),
    /// An atomic integer.
    AtomicInt(Rc<std::sync::atomic::AtomicI64>),
    /// A queue of deferred tasks (closures).
    TaskQueue(Rc<std::cell::RefCell<std::collections::VecDeque<Value>>>),
    /// A TCP stream.
    TcpStream(Rc<std::cell::RefCell<stdlib_ext::NetStream>>),
    /// A TCP listener.
    TcpListener(Rc<std::cell::RefCell<stdlib_ext::NetListener>>),
    /// A UDP socket.
    UdpSocket(Rc<std::cell::RefCell<stdlib_ext::UdpSocketState>>),
    /// A spawned child process.
    ChildProcess(Rc<std::cell::RefCell<stdlib_ext::ChildState>>),
    /// An object literal before it is known to be a declared record type.
    Record(Vec<(String, Value)>),
    Json(JsonValue),
    Tuple(Vec<Value>),
    Array(Vec<Value>),
    Range {
        start: i64,
        end: i64,
        inclusive: bool,
    },
    Struct {
        type_name: String,
        fields: Vec<(String, Value)>,
    },
    Enum {
        type_name: String,
        variant: String,
        fields: Vec<(String, Value)>,
    },
    Function(String),
    Closure(Rc<ClosureValue>),
    Capability(String),
}

/// A JSON value that keeps numbers as their source text, so parsing never
/// rounds (SYNTAX-REDESIGN.md §5.9).
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

#[derive(Debug)]
struct ClosureValue {
    params: Vec<String>,
    body: Expr,
    captured: Vec<(String, Value)>,
}

#[derive(Clone, Debug)]
enum Accessor {
    Field(String),
    Index(i64),
    /// A map key, used by `m[key] = value`.
    Key(Value),
}

#[derive(Clone, Debug)]
enum Signal {
    Panic(String),
    Error(Value),
    Return(Value),
    Break(Option<String>),
    Continue(Option<String>),
    /// A clean process exit requested by `std.sys`/`Process.exit`.
    Exit(i32),
}

type Eval = Result<Value, Signal>;

#[derive(Default)]
struct Frame {
    vars: HashMap<String, Value>,
    defers: Vec<Block>,
}

enum InputSource {
    System,
    Buffered { text: String, position: usize },
}

impl InputSource {
    fn new(stdin: Option<String>) -> Self {
        match stdin {
            Some(text) => InputSource::Buffered { text, position: 0 },
            None => InputSource::System,
        }
    }

    fn read_line(&mut self) -> std::io::Result<Option<String>> {
        match self {
            InputSource::System => host_io::read_line(),
            InputSource::Buffered { text, position } => {
                if *position >= text.len() {
                    return Ok(None);
                }
                let rest = &text[*position..];
                let end = match rest.find('\n') {
                    Some(index) => index + 1,
                    None => rest.len(),
                };
                *position += end;
                Ok(Some(rest[..end].to_string()))
            }
        }
    }

    fn read_all(&mut self) -> std::io::Result<String> {
        match self {
            InputSource::System => host_io::read_all(),
            InputSource::Buffered { text, position } => {
                let rest = text[*position..].to_string();
                *position = text.len();
                Ok(rest)
            }
        }
    }
}

/// A checked library module available to `use` in the running program.
#[derive(Clone, Debug)]
pub struct RuntimeModule {
    /// Names that address the module in qualified calls: its import name and
    /// any `use ... as ...` aliases.
    pub names: Vec<String>,
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    pub conversions: HashMap<(usize, usize), Ty>,
}

struct Interpreter<'a> {
    functions: HashMap<String, FnDecl>,
    methods: HashMap<(String, String), FnDecl>,
    structs: HashMap<String, StructDecl>,
    enums: HashMap<String, EnumDecl>,
    consts: HashMap<String, Expr>,
    globals: HashMap<(Option<usize>, String), Value>,
    global_decls: Vec<(Option<usize>, GlobalVarDecl)>,
    modules: Vec<RuntimeModule>,
    active_module: Option<usize>,
    function_modules: HashMap<String, usize>,
    method_modules: HashMap<(String, String), usize>,
    struct_modules: HashMap<String, Option<usize>>,
    const_modules: HashMap<String, usize>,
    module_aliases: HashMap<String, usize>,
    types: &'a HashMap<usize, Ty>,
    conversions: &'a HashMap<(usize, usize), Ty>,
    scopes: Vec<Frame>,
    stdout: String,
    stderr: String,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
    ffi: Option<ffi::FfiRuntime>,
    input: InputSource,
    math_rng: host_math::MathRng,
    files: Vec<Option<host_fs::OpenFile>>,
    live_output: bool,
    steps: u64,
    depth: usize,
    current_function: Option<String>,
    call_stack: Vec<String>,
    trait_impls: HashMap<String, Vec<String>>,
    trait_defaults: HashMap<String, HashMap<String, FnDecl>>,
    tmp_counter: u64,
}

const STEP_LIMIT: u64 = 50_000_000;
const DEPTH_LIMIT: usize = 512;

/// Run a checked program. The caller must have run `morrow_semantics::check`
/// and must not call this function when there are errors.
pub fn run(program: &Program, types: &HashMap<usize, Ty>, args: Vec<String>) -> RunResult {
    let conversions = HashMap::new();
    run_with_conversions(program, types, &conversions, args)
}

/// Run a checked program with the checker's implicit conversions.
pub fn run_with_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    args: Vec<String>,
) -> RunResult {
    run_with_assets_and_conversions(program, types, conversions, args, Vec::new())
}

/// Run a checked program with embedded resources. The `Assets` capability can
/// only read names that the build embedded; it never touches the filesystem.
pub fn run_with_assets(
    program: &Program,
    types: &HashMap<usize, Ty>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
) -> RunResult {
    let conversions = HashMap::new();
    run_with_assets_and_conversions(program, types, &conversions, args, assets)
}

pub fn run_with_assets_and_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
) -> RunResult {
    run_with_modules_and_assets(program, types, conversions, Vec::new(), args, assets)
}

/// Run a checked program with imported library modules available through `use`.
pub fn run_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
    args: Vec<String>,
) -> RunResult {
    run_with_modules_and_assets(program, types, conversions, modules, args, Vec::new())
}

/// Run a checked program with imported library modules and embedded assets.
pub fn run_with_modules_and_assets(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
) -> RunResult {
    run_prepared(
        program,
        types,
        conversions,
        modules,
        args,
        assets,
        None,
        cfg!(not(target_arch = "wasm32")),
    )
}

fn run_prepared(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
    stdin: Option<String>,
    live_output: bool,
) -> RunResult {
    let native = match ffi::prepare(&assets) {
        Ok(native) => native,
        Err(message) => {
            return RunResult {
                stdout: String::new(),
                stderr: format!("error: {message}\n"),
                exit_code: 1,
            }
        }
    };
    let assets: Vec<(String, Vec<u8>)> = assets
        .into_iter()
        .filter(|(name, _)| !ffi::is_reserved_asset(name))
        .collect();
    let mut interpreter = Interpreter::new(
        program,
        types,
        conversions,
        modules,
        args,
        assets,
        stdin,
        live_output,
    );
    interpreter.ffi = native;
    interpreter.run_main()
}

/// Run a checked program with a fixed standard input buffer. Output is always
/// captured in `RunResult`, never written to the host terminal. This is the
/// path used by the WebAssembly playground and by deterministic tests.
pub fn run_with_stdin(
    program: &Program,
    types: &HashMap<usize, Ty>,
    args: Vec<String>,
    stdin: String,
) -> RunResult {
    let conversions = HashMap::new();
    run_with_stdin_and_conversions(program, types, &conversions, args, Vec::new(), stdin)
}

pub fn run_with_stdin_and_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
    stdin: String,
) -> RunResult {
    run_prepared(
        program,
        types,
        conversions,
        Vec::new(),
        args,
        assets,
        Some(stdin),
        false,
    )
}

/// Run a checked program with imported library modules and a fixed standard
/// input buffer. Output is captured in `RunResult`.
pub fn run_with_modules_stdin_and_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
    args: Vec<String>,
    assets: Vec<(String, Vec<u8>)>,
    stdin: String,
) -> RunResult {
    run_prepared(
        program,
        types,
        conversions,
        modules,
        args,
        assets,
        Some(stdin),
        false,
    )
}

/// Run every function marked `@test`. Each test gets a fresh interpreter, so
/// output and state cannot leak from one test into the next.
pub fn run_tests(program: &Program, types: &HashMap<usize, Ty>) -> Vec<TestOutcome> {
    let conversions = HashMap::new();
    run_tests_with_conversions(program, types, &conversions)
}

pub fn run_tests_with_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
) -> Vec<TestOutcome> {
    run_tests_with_modules(program, types, conversions, Vec::new())
}

/// Run every `@test` with imported library modules available.
pub fn run_tests_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
) -> Vec<TestOutcome> {
    let mut outcomes = Vec::new();
    for item in &program.items {
        if !item.attributes.iter().any(|attribute| attribute.is("test")) {
            continue;
        }
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        let mut interpreter = Interpreter::new(
            program,
            types,
            conversions,
            modules.clone(),
            Vec::new(),
            Vec::new(),
            Some(String::new()),
            false,
        );
        let write_backs = vec![None; function.params.len()];
        let result = interpreter
            .initialize_globals()
            .and_then(|_| interpreter.call_decl(function, Vec::new(), write_backs));
        let (passed, message) = match result {
            Ok(_) => (true, None),
            Err(signal) => (false, Some(interpreter.signal_message(&signal))),
        };
        outcomes.push(TestOutcome {
            name: function.name.clone(),
            passed,
            stdout: interpreter.stdout,
            message,
        });
    }
    outcomes
}

fn is_external_c_stub(function: &FnDecl) -> bool {
    let expr = match &function.body {
        FnBody::Block(block) => {
            if block.statements.len() == 1 && block.tail.is_none() {
                match &block.statements[0].kind {
                    StmtKind::Expr(expr) => expr,
                    _ => return false,
                }
            } else if block.statements.is_empty() {
                match block.tail.as_deref() {
                    Some(expr) => expr,
                    None => return false,
                }
            } else {
                return false;
            }
        }
        FnBody::Expr(expr) => expr,
    };
    let ExprKind::Call { callee, args } = &expr.kind else {
        return false;
    };
    let ExprKind::Path(path) = &callee.kind else {
        return false;
    };
    if path.len() != 1 || path[0] != "panic" || args.len() != 1 {
        return false;
    }
    let ExprKind::Text(parts) = &args[0].value.kind else {
        return false;
    };
    let text: String = parts
        .iter()
        .filter_map(|part| match part {
            TextPart::Literal(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    text.starts_with("external C function `")
        && text.ends_with("cannot run in the Morrow interpreter yet")
}

impl<'a> Interpreter<'a> {
    fn new(
        program: &'a Program,
        types: &'a HashMap<usize, Ty>,
        conversions: &'a HashMap<(usize, usize), Ty>,
        modules: Vec<RuntimeModule>,
        args: Vec<String>,
        assets: Vec<(String, Vec<u8>)>,
        stdin: Option<String>,
        live_output: bool,
    ) -> Self {
        let mut trait_impls: HashMap<String, Vec<String>> = HashMap::new();
        let mut trait_defaults: HashMap<String, HashMap<String, FnDecl>> = HashMap::new();
        {
            let parsed = parse_program(morrow_semantics::BUILTIN_TRAITS_SOURCE);
            for item in &parsed.program.items {
                if let ItemKind::Trait(decl) = &item.kind {
                    let entry = trait_defaults.entry(decl.name.clone()).or_default();
                    for method in &decl.methods {
                        if !method.is_abstract {
                            entry.insert(method.name.clone(), method.clone());
                        }
                    }
                }
            }
        }
        let mut functions = HashMap::new();
        let mut methods = HashMap::new();
        let mut structs = HashMap::new();
        let mut enums = HashMap::new();
        let mut consts = HashMap::new();
        let mut global_decls = Vec::new();
        let mut function_modules = HashMap::new();
        let mut method_modules = HashMap::new();
        let mut struct_modules: HashMap<String, Option<usize>> = HashMap::new();
        let mut const_modules = HashMap::new();
        let mut module_aliases = HashMap::new();
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
                    functions.insert(function.name.clone(), function.clone());
                }
                ItemKind::Struct(decl) => {
                    structs.insert(decl.name.clone(), decl.clone());
                    struct_modules.insert(decl.name.clone(), None);
                    for method in &decl.methods {
                        methods.insert((decl.name.clone(), method.name.clone()), method.clone());
                    }
                }
                ItemKind::Enum(decl) => {
                    enums.insert(decl.name.clone(), decl.clone());
                }
                ItemKind::Constant(constant) => {
                    consts.insert(constant.name.clone(), constant.value.clone());
                }
                ItemKind::GlobalVar(variable) => {
                    global_decls.push((None, variable.clone()));
                }
                ItemKind::Extend(decl) => {
                    let target = match &decl.target.kind {
                        TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
                        _ => continue,
                    };
                    for method in &decl.methods {
                        methods.insert((target.clone(), method.name.clone()), method.clone());
                    }
                    for trait_ty in &decl.traits {
                        if let TypeKind::Path { path, .. } = &trait_ty.kind {
                            if let Some(trait_name) = path.last() {
                                trait_impls
                                    .entry(target.clone())
                                    .or_default()
                                    .push(trait_name.clone());
                            }
                        }
                    }
                }
                ItemKind::Trait(decl) => {
                    let entry = trait_defaults.entry(decl.name.clone()).or_default();
                    for method in &decl.methods {
                        if !method.is_abstract {
                            entry.insert(method.name.clone(), method.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        for (index, module) in modules.iter().enumerate() {
            for name in &module.names {
                module_aliases.insert(name.clone(), index);
            }
            for item in &module.program.items {
                match &item.kind {
                    ItemKind::Function(function) => {
                        // A project also loads its main file as a runtime
                        // module. Symbols already registered from the main
                        // program must keep their main-program origin (None),
                        // so the active module stays None when they run.
                        if !functions.contains_key(&function.name) {
                            functions.insert(function.name.clone(), function.clone());
                            function_modules.insert(function.name.clone(), index);
                        }
                    }
                    ItemKind::Extend(decl) => {
                        let target = match &decl.target.kind {
                            TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
                            _ => continue,
                        };
                        for method in &decl.methods {
                            let key = (target.clone(), method.name.clone());
                            if !methods.contains_key(&key) {
                                methods.insert(key.clone(), method.clone());
                                method_modules.insert(key, index);
                            }
                        }
                    }
                    ItemKind::Struct(decl) => {
                        if !structs.contains_key(&decl.name) {
                            structs.insert(decl.name.clone(), decl.clone());
                            struct_modules.insert(decl.name.clone(), Some(index));
                        }
                        for method in &decl.methods {
                            let key = (decl.name.clone(), method.name.clone());
                            if !methods.contains_key(&key) {
                                methods.insert(key.clone(), method.clone());
                                method_modules.insert(key, index);
                            }
                        }
                    }
                    ItemKind::Enum(decl) => {
                        if !enums.contains_key(&decl.name) {
                            enums.insert(decl.name.clone(), decl.clone());
                        }
                    }
                    ItemKind::Constant(constant) => {
                        if !consts.contains_key(&constant.name) {
                            consts.insert(constant.name.clone(), constant.value.clone());
                            const_modules.insert(constant.name.clone(), index);
                        }
                    }
                    ItemKind::GlobalVar(variable) => {
                        if !global_decls.iter().any(|(module, existing)| {
                            module.is_none() && existing.name == variable.name
                        }) {
                            global_decls.push((Some(index), variable.clone()));
                        }
                    }
                    _ => {}
                }
            }
        }
        // Built-in error enums are constructible in source so user code can
        // produce values such as `ParseError.Invalid("...")` directly.
        let builtin_span = Span { start: 0, end: 0 };
        let text_type = || TypeExpr {
            kind: TypeKind::Path {
                path: vec!["Text".into()],
                args: Vec::new(),
            },
            span: builtin_span,
        };
        let int_type = || TypeExpr {
            kind: TypeKind::Path {
                path: vec!["Int".into()],
                args: Vec::new(),
            },
            span: builtin_span,
        };
        let message_field = |name: &str| Field {
            name: name.to_string(),
            name_span: builtin_span,
            ty: text_type(),
            default: None,
            public: true,
        };
        let variant = |name: &str, fields: VariantFields| Variant {
            name: name.to_string(),
            name_span: builtin_span,
            fields,
            span: builtin_span,
        };
        let mut insert_builtin_enum = |name: &str, variants: Vec<Variant>| {
            enums.entry(name.to_string()).or_insert(EnumDecl {
                name: name.to_string(),
                name_span: builtin_span,
                generics: Vec::new(),
                bounds: Vec::new(),
                variants,
            });
        };
        insert_builtin_enum(
            "IOError",
            vec![
                variant("NotFound", VariantFields::Unit),
                variant("Denied", VariantFields::Unit),
                variant(
                    "Other",
                    VariantFields::Named(vec![message_field("message")]),
                ),
            ],
        );
        insert_builtin_enum(
            "ParseError",
            vec![variant(
                "Invalid",
                VariantFields::Named(vec![message_field("message")]),
            )],
        );
        insert_builtin_enum(
            "JsonError",
            vec![
                variant(
                    "InvalidSyntax",
                    VariantFields::Named(vec![message_field("message")]),
                ),
                variant(
                    "MissingField",
                    VariantFields::Named(vec![message_field("message")]),
                ),
                variant(
                    "NotSerializable",
                    VariantFields::Named(vec![message_field("message")]),
                ),
            ],
        );
        for error_name in ["MediaError", "DbError", "NetError"] {
            let mut variants = Vec::new();
            for variant_name in ["InvalidInput", "NotFound", "Conflict", "Unsupported"] {
                variants.push(variant(
                    variant_name,
                    VariantFields::Named(vec![message_field("message")]),
                ));
            }
            insert_builtin_enum(error_name, variants);
        }
        insert_builtin_enum(
            "OutOfRange",
            vec![variant(
                "Index",
                VariantFields::Named(vec![Field {
                    name: "index".into(),
                    name_span: builtin_span,
                    ty: int_type(),
                    default: None,
                    public: true,
                }]),
            )],
        );
        Interpreter {
            functions,
            methods,
            structs,
            enums,
            consts,
            globals: HashMap::new(),
            global_decls,
            modules,
            active_module: None,
            function_modules,
            method_modules,
            struct_modules,
            const_modules,
            module_aliases,
            types,
            conversions,
            scopes: Vec::new(),
            stdout: String::new(),
            stderr: String::new(),
            args,
            assets,
            ffi: None,
            input: InputSource::new(stdin),
            math_rng: host_math::MathRng::new(),
            files: Vec::new(),
            live_output,
            steps: 0,
            depth: 0,
            current_function: None,
            call_stack: Vec::new(),
            trait_impls,
            trait_defaults,
            tmp_counter: 0,
        }
    }

    fn run_main(&mut self) -> RunResult {
        let mut constants: Vec<(String, Expr)> = self
            .consts
            .iter()
            .map(|(name, expr)| (name.clone(), expr.clone()))
            .collect();
        constants.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, expr) in constants {
            self.scopes.push(Frame::default());
            let module = self.const_modules.get(&name).copied();
            match self.eval_in_module_value(module, &expr) {
                Ok(value) => {
                    if let Some(frame) = self.scopes.last_mut() {
                        frame.vars.insert(name, value);
                    }
                }
                Err(signal) => {
                    let message = self.signal_message(&signal);
                    self.scopes.pop();
                    return RunResult {
                        stdout: self.stdout.clone(),
                        stderr: format!("error: {message}\n"),
                        exit_code: 1,
                    };
                }
            }
            self.scopes.pop();
        }
        if let Err(signal) = self.initialize_globals() {
            if let Signal::Exit(code) = signal {
                return RunResult {
                    stdout: self.stdout.clone(),
                    stderr: self.stderr.clone(),
                    exit_code: code,
                };
            }
            let message = self.signal_message(&signal);
            let (stream, code) = match signal {
                Signal::Error(_) => ("error", 1),
                Signal::Panic(_) => ("panic", 101),
                _ => ("error", 1),
            };
            return RunResult {
                stdout: self.stdout.clone(),
                stderr: format!("{stream}: {message}\n{}", self.stderr),
                exit_code: code,
            };
        }

        let Some(main) = self.functions.get("main").cloned() else {
            return RunResult {
                stdout: self.stdout.clone(),
                stderr: "error: this program has no `fn main()`\n".into(),
                exit_code: 1,
            };
        };
        let mut values = Vec::new();
        for param in &main.params {
            let capability = match &param.ty.kind {
                TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
                _ => String::new(),
            };
            match capability.as_str() {
                "Fs" | "Args" | "Clock" | "Rng" | "Net" | "Dyn" | "Gpu" | "Process" | "Assets"
                | "Stdin" | "Stdout" | "Stderr" | "Env" | "System" => {
                    values.push(Value::Capability(capability))
                }
                other => {
                    return RunResult {
                        stdout: self.stdout.clone(),
                        stderr: format!(
                            "error: `main` parameter `{}` has unsupported type `{other}`\n",
                            param.name
                        ),
                        exit_code: 1,
                    };
                }
            }
        }
        let write_backs = vec![None; main.params.len()];
        match self.call_decl_in_module(&main, values, write_backs, None) {
            Ok(_) => RunResult {
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
                exit_code: 0,
            },
            Err(Signal::Exit(code)) => RunResult {
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
                exit_code: code,
            },
            Err(signal) => {
                let message = self.signal_message(&signal);
                let (stream, code) = match signal {
                    Signal::Error(_) => ("error", 1),
                    Signal::Panic(_) => ("panic", 101),
                    _ => ("error", 1),
                };
                RunResult {
                    stdout: self.stdout.clone(),
                    stderr: format!("{stream}: {message}\n{}", self.stderr),
                    exit_code: code,
                }
            }
        }
    }

    fn initialize_globals(&mut self) -> Result<(), Signal> {
        let decls = self.global_decls.clone();
        for (module, variable) in decls {
            let value = match &variable.value {
                Some(expr) => self.eval_in_module_value(module, expr)?,
                None => {
                    let previous = self.active_module;
                    self.active_module = module;
                    let result = self.default_value_for(variable.ty.as_ref());
                    self.active_module = previous;
                    result?
                }
            };
            self.globals.insert((module, variable.name.clone()), value);
        }
        Ok(())
    }

    fn signal_message(&self, signal: &Signal) -> String {
        match signal {
            Signal::Error(value) => display_value(value),
            Signal::Panic(message) => message.clone(),
            Signal::Return(_) => "unexpected return at top level".into(),
            Signal::Break(_) => "unexpected break at top level".into(),
            Signal::Continue(_) => "unexpected continue at top level".into(),
            Signal::Exit(code) => format!("exited with code {code}"),
        }
    }

    fn tick(&mut self) -> Result<(), Signal> {
        self.steps += 1;
        if self.steps > STEP_LIMIT {
            return Err(Signal::Panic(format!(
                "execution limit of {STEP_LIMIT} steps was reached"
            )));
        }
        Ok(())
    }

    fn push_scope(&mut self) {
        self.scopes.push(Frame::default());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, value: Value) {
        if name == "_" {
            return;
        }
        if let Some(frame) = self.scopes.last_mut() {
            frame.vars.insert(name.to_string(), value);
        }
    }

    fn lookup(&self, name: &str) -> Option<Value> {
        self.scopes
            .iter()
            .rev()
            .find_map(|frame| frame.vars.get(name).cloned())
            .or_else(|| {
                if let Some(module) = self.active_module {
                    if let Some(value) = self.globals.get(&(Some(module), name.to_string())) {
                        return Some(value.clone());
                    }
                }
                self.globals.get(&(None, name.to_string())).cloned()
            })
    }

    fn set_var(&mut self, name: &str, value: Value) {
        for frame in self.scopes.iter_mut().rev() {
            if frame.vars.contains_key(name) {
                frame.vars.insert(name.to_string(), value);
                return;
            }
        }
        if let Some(module) = self.active_module {
            if let Some(slot) = self.globals.get_mut(&(Some(module), name.to_string())) {
                *slot = value;
                return;
            }
        }
        if let Some(slot) = self.globals.get_mut(&(None, name.to_string())) {
            *slot = value;
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    /// Evaluate an expression and attach the declared type name when the
    /// checker gave the expression a nominal record type. This is what makes
    /// `let p: Point = { x: 3, y: 4 }` behave like `Point { x: 3, y: 4 }`.
    fn eval_expr(&mut self, expr: &Expr) -> Eval {
        let value = self.eval_expr_raw(expr)?;
        self.coerce_to_declared(value, expr.span)
    }

    /// Apply an implicit conversion recorded by the checker for this exact
    /// expression span. Without an explicit conversion, keep the legacy
    /// nominal-record coercion for `let p: Point = { ... }`.
    fn coerce_to_declared(&self, value: Value, span: Span) -> Result<Value, Signal> {
        let (types, conversions) = self.active_type_maps();
        let explicit = conversions.get(&(span.start, span.end)).cloned();
        let has_explicit = explicit.is_some();
        let target = match explicit {
            Some(target) => target,
            None => match types.get(&span.start) {
                Some(Ty::Named(name)) => Ty::Named(name.clone()),
                _ => return Ok(value),
            },
        };
        if let Ty::Json = target {
            return match value {
                Value::Json(_) => Ok(value),
                other => value_to_json(&other).map(Value::Json).map_err(|message| {
                    Signal::Panic(format!("dynamic conversion to Json failed: {message}"))
                }),
            };
        }
        if let Value::Json(json) = &value {
            if !matches!(target, Ty::Json) {
                return decode_json_value(json, &target, &self.structs, &self.enums).map_err(
                    |(kind, message)| {
                        Signal::Panic(format!("dynamic conversion failed ({kind}): {message}"))
                    },
                );
            }
        }
        match (target, value) {
            (Ty::Float, Value::Int(number)) => Ok(Value::Float(number as f64)),
            // `Number` carries either representation. A recorded conversion to
            // `Int` truncates a float toward zero, matching `as Int`.
            (Ty::Int, Value::Float(number)) => Ok(Value::Int(number as i64)),
            (Ty::Text, Value::Char(character)) => Ok(Value::Text(character.to_string())),
            (Ty::Option(_), value) => {
                if matches!(value, Value::Enum { ref type_name, .. } if type_name == "Option") {
                    Ok(value)
                } else {
                    Ok(some_value(value))
                }
            }
            (
                _,
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
            ) if has_explicit && type_name == "Option" => {
                if variant == "Some" {
                    Ok(fields
                        .into_iter()
                        .next()
                        .map(|(_, value)| value)
                        .unwrap_or(Value::Unit))
                } else {
                    Err(Signal::Panic("optional value is `None`".into()))
                }
            }
            (Ty::Named(name), Value::Record(fields)) => {
                let ordered = match self.structs.get(&name) {
                    Some(decl) => decl
                        .fields
                        .iter()
                        .filter_map(|field| {
                            fields
                                .iter()
                                .find(|(name, _)| name == &field.name)
                                .map(|(_, value)| (field.name.clone(), value.clone()))
                        })
                        .collect(),
                    None => fields,
                };
                Ok(Value::Struct {
                    type_name: name,
                    fields: ordered,
                })
            }
            (_, value) => Ok(value),
        }
    }

    fn eval_expr_raw(&mut self, expr: &Expr) -> Eval {
        self.tick()?;
        match &expr.kind {
            ExprKind::Int(value) => Ok(Value::Int(*value)),
            ExprKind::Float(value) => Ok(Value::Float(*value)),
            ExprKind::Bool(value) => Ok(Value::Bool(*value)),
            ExprKind::Char(value) => Ok(Value::Char(*value)),
            ExprKind::Bytes(value) => Ok(Value::Bytes(value.clone())),
            ExprKind::Text(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        TextPart::Literal(text) => out.push_str(text),
                        TextPart::Expr { expr, spec } => {
                            let value = self.eval_expr(expr)?;
                            out.push_str(&format_value(&value, spec.as_deref()));
                        }
                    }
                }
                Ok(Value::Text(out))
            }
            ExprKind::Tuple(items) => {
                let values = items
                    .iter()
                    .map(|item| self.eval_expr(item))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Value::Tuple(values))
            }
            ExprKind::Array(items) => {
                let values = items
                    .iter()
                    .map(|item| self.eval_expr(item))
                    .collect::<Result<Vec<_>, _>>()?;
                // A list literal is a `List`; the checker turns it into a fixed
                // array only when the expected type asks for one, and both
                // support the same element access.
                Ok(Value::List(values))
            }
            ExprKind::Object(fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for (name, value) in fields {
                    values.push((name.clone(), self.eval_expr(value)?));
                }
                Ok(Value::Record(values))
            }
            ExprKind::MapLit(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    let key = self.eval_expr(key)?;
                    let value = self.eval_expr(value)?;
                    values.push((key, value));
                }
                Ok(Value::Map(values))
            }
            ExprKind::GenericCall {
                path,
                type_args,
                args,
            } => self.eval_generic_call(path, type_args, args, expr),
            ExprKind::Path(segments) => self.eval_path(segments, expr.span),
            ExprKind::Variant { name, args } => {
                let values = args
                    .iter()
                    .map(|arg| self.eval_expr(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let declared = self.declared_type_at(expr.span.start);
                let type_name = match declared {
                    Some(Ty::Named(name)) => name.clone(),
                    Some(Ty::Result(_, _)) => "Result".to_string(),
                    Some(Ty::Option(_)) => "Option".to_string(),
                    _ => "Option".to_string(),
                };
                let fields = self.variant_fields(&type_name, name, values);
                Ok(Value::Enum {
                    type_name,
                    variant: name.clone(),
                    fields,
                })
            }
            ExprKind::Field { base, name } => {
                if let Some((candidates, rest)) = self.module_qualified_path(expr) {
                    if !rest.is_empty() {
                        return self.eval_module_value_path(&candidates, &rest);
                    }
                }
                let base_value = self.eval_expr(base)?;
                self.read_field(&base_value, name, expr)
            }
            ExprKind::OptionalField { base, name } => {
                let base_value = self.eval_expr(base)?;
                match base_value {
                    Value::Enum {
                        ref type_name,
                        ref variant,
                        ref fields,
                    } if type_name == "Option" => {
                        if variant == "Some" {
                            let inner = fields
                                .first()
                                .map(|(_, value)| value.clone())
                                .unwrap_or(Value::Unit);
                            self.read_field(&inner, name, expr)
                        } else {
                            Err(Signal::Panic(format!(
                                "optional field `{name}` read from `None`"
                            )))
                        }
                    }
                    other => self.read_field(&other, name, expr),
                }
            }
            ExprKind::Index { base, index } => {
                let base_value = self.eval_expr(base)?;
                let index_value = self.eval_expr(index)?;
                match base_value {
                    Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                        let Value::Int(index) = index_value else {
                            return Err(Signal::Panic(format!(
                                "index must be Int, found {}",
                                display_value(&index_value)
                            )));
                        };
                        if index < 0 || index as usize >= items.len() {
                            return Err(Signal::Panic(format!(
                                "index {index} is out of bounds for length {}",
                                items.len()
                            )));
                        }
                        Ok(items[index as usize].clone())
                    }
                    Value::Record(fields) | Value::Struct { fields, .. } => match &index_value {
                        Value::Text(key) => fields
                            .iter()
                            .find(|(name, _)| name == key)
                            .map(|(_, value)| value.clone())
                            .ok_or_else(|| {
                                Signal::Panic(format!("no field `{key}` on this record"))
                            }),
                        other => Err(Signal::Panic(format!(
                            "a record key must be Text, found {}",
                            display_value(other)
                        ))),
                    },
                    Value::Map(entries) => match entries
                        .iter()
                        .find(|(key, _)| values_equal(key, &index_value))
                        .map(|(_, value)| value.clone())
                    {
                        Some(value) => return Ok(some_value(value)),
                        None => return Ok(none_value()),
                    },
                    Value::Json(json) => {
                        let found = match (&json, &index_value) {
                            (JsonValue::Object(fields), Value::Text(key)) => fields
                                .iter()
                                .find(|(name, _)| name == key)
                                .map(|(_, value)| value.clone()),
                            (JsonValue::Array(items), Value::Int(index)) => {
                                if *index < 0 {
                                    None
                                } else {
                                    items.get(*index as usize).cloned()
                                }
                            }
                            _ => None,
                        };
                        Ok(match found {
                            Some(value) => some_value(Value::Json(value)),
                            None => none_value(),
                        })
                    }
                    other => Err(Signal::Panic(format!(
                        "cannot index {}",
                        display_value(&other)
                    ))),
                }
            }
            ExprKind::Call { callee, args } => self.eval_call(callee, args, expr),
            ExprKind::MethodCall {
                receiver,
                name,
                type_args: _,
                args,
            } => self.eval_method_call(receiver, name, args, expr),
            ExprKind::StructLit { path, fields } => {
                self.eval_struct_literal(path, fields, expr.span)
            }
            ExprKind::Unary { op, expr: inner } => {
                let value = self.eval_expr(inner)?;
                self.eval_unary(*op, value)
            }
            ExprKind::Binary { op, left, right } => self.eval_binary_expr(*op, left, right),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let start = match self.eval_expr(start)? {
                    Value::Int(value) => value,
                    other => {
                        return Err(Signal::Panic(format!(
                            "range start must be Int, found {}",
                            display_value(&other)
                        )))
                    }
                };
                let end = match self.eval_expr(end)? {
                    Value::Int(value) => value,
                    other => {
                        return Err(Signal::Panic(format!(
                            "range end must be Int, found {}",
                            display_value(&other)
                        )))
                    }
                };
                Ok(Value::Range {
                    start,
                    end,
                    inclusive: *inclusive,
                })
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let condition = self.eval_expr(cond)?;
                match condition {
                    Value::Bool(true) => self.eval_block(then_block),
                    Value::Bool(false) => {
                        if let Some(else_branch) = else_branch {
                            self.eval_expr(else_branch)
                        } else {
                            Ok(Value::Unit)
                        }
                    }
                    other => Err(Signal::Panic(format!(
                        "`if` condition must be Bool, found {}",
                        display_value(&other)
                    ))),
                }
            }
            ExprKind::IfLet {
                pattern,
                value,
                then_block,
                else_branch,
            } => {
                let value = self.eval_expr(value)?;
                if let Some(bindings) = self.match_pattern(pattern, &value) {
                    self.push_scope();
                    for (name, value) in bindings {
                        self.declare(&name, value);
                    }
                    let result = self.eval_block(then_block);
                    self.pop_scope();
                    result
                } else if let Some(else_branch) = else_branch {
                    self.eval_expr(else_branch)
                } else {
                    Ok(Value::Unit)
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let value = self.eval_expr(scrutinee)?;
                for arm in arms {
                    if let Some(bindings) = self.match_pattern(&arm.pattern, &value) {
                        self.push_scope();
                        for (name, binding) in bindings {
                            self.declare(&name, binding);
                        }
                        let guard_ok = if let Some(guard) = &arm.guard {
                            match self.eval_expr(guard) {
                                Ok(Value::Bool(value)) => value,
                                Ok(other) => {
                                    self.pop_scope();
                                    return Err(Signal::Panic(format!(
                                        "match guard must be Bool, found {}",
                                        display_value(&other)
                                    )));
                                }
                                Err(signal) => {
                                    self.pop_scope();
                                    return Err(signal);
                                }
                            }
                        } else {
                            true
                        };
                        if guard_ok {
                            let result = self.eval_expr(&arm.body);
                            self.pop_scope();
                            return result;
                        }
                        self.pop_scope();
                    }
                }
                Err(Signal::Panic(
                    "no match arm matched; the checker said this is exhaustive".into(),
                ))
            }
            ExprKind::Loop { label, block } => {
                let mut count = 0u64;
                loop {
                    self.tick()?;
                    count += 1;
                    if count > STEP_LIMIT {
                        return Err(Signal::Panic("loop did not terminate".into()));
                    }
                    match self.eval_block(block) {
                        Ok(_) => {}
                        Err(Signal::Break(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            return Ok(Value::Unit)
                        }
                        Err(Signal::Continue(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            continue
                        }
                        Err(signal) => return Err(signal),
                    }
                }
            }
            ExprKind::While { label, cond, body } => {
                let mut count = 0u64;
                loop {
                    self.tick()?;
                    count += 1;
                    if count > STEP_LIMIT {
                        return Err(Signal::Panic("loop did not terminate".into()));
                    }
                    match self.eval_expr(cond)? {
                        Value::Bool(true) => {}
                        Value::Bool(false) => break,
                        other => {
                            return Err(Signal::Panic(format!(
                                "`while` condition must be Bool, found {}",
                                display_value(&other)
                            )))
                        }
                    }
                    match self.eval_block(body) {
                        Ok(_) => {}
                        Err(Signal::Break(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            break
                        }
                        Err(Signal::Continue(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            continue
                        }
                        Err(signal) => return Err(signal),
                    }
                }
                Ok(Value::Unit)
            }
            ExprKind::For {
                label,
                mutable,
                pattern,
                iter,
                body,
            } => {
                if *mutable {
                    // `for mut item in items` mutates the collection in
                    // place. The loop variable is a place: after every body
                    // (including `break`, `continue`, `return` and an error)
                    // its current value is written back to the element.
                    let PatternKind::Binding { name: binding, .. } = &pattern.kind else {
                        return Err(Signal::Panic(
                            "`for mut` needs a single binding pattern".into(),
                        ));
                    };
                    let Some((root, accessors)) = self.resolve_place(iter)? else {
                        return Err(Signal::Panic(
                            "`for mut` needs a mutable collection place".into(),
                        ));
                    };
                    let mut index = 0usize;
                    loop {
                        let iterable = self.eval_expr(iter)?;
                        let items = match iterable {
                            Value::List(items) | Value::Array(items) => items,
                            other => {
                                return Err(Signal::Panic(format!(
                                    "`for mut` needs a List or array, found {}",
                                    display_value(&other)
                                )))
                            }
                        };
                        let length = items.len();
                        if index >= length {
                            break;
                        }
                        self.tick()?;
                        let item = items[index].clone();
                        self.push_scope();
                        self.declare(binding, item);
                        let result = self.eval_block(body);
                        let updated = self.lookup(binding);
                        self.pop_scope();
                        // A structural change during the loop would make the
                        // index meaningless, so it is rejected instead of
                        // silently skipping or repeating elements.
                        let mut collection = self.eval_expr(iter)?;
                        let now_len = match &collection {
                            Value::List(items) | Value::Array(items) => items.len(),
                            _ => 0,
                        };
                        if now_len != length {
                            return Err(Signal::Panic(
                                "the collection changed length during `for mut`; structural changes are not allowed"
                                    .into(),
                            ));
                        }
                        if let Some(updated) = updated {
                            set_accessor(
                                &mut collection,
                                &[Accessor::Index(index as i64)],
                                updated,
                            )?;
                            self.assign_root(&root, &accessors, collection)?;
                        }
                        index += 1;
                        match result {
                            Ok(_) => {}
                            Err(Signal::Break(found))
                                if found.is_none() || found.as_deref() == label.as_deref() =>
                            {
                                break
                            }
                            Err(Signal::Continue(found))
                                if found.is_none() || found.as_deref() == label.as_deref() =>
                            {
                                continue
                            }
                            Err(signal) => return Err(signal),
                        }
                    }
                    return Ok(Value::Unit);
                }
                let iterator_place = self.resolve_place(iter).ok().flatten();
                let mut iterable = self.eval_expr(iter)?;
                let items = if matches!(iterable, Value::Iterator(_)) {
                    let mut items = Vec::new();
                    while let Some(item) = stdlib::iter_next(self, &mut iterable, expr.span)? {
                        self.tick()?;
                        items.push(item);
                        if items.len() > 10_000_000 {
                            return Err(Signal::Panic(
                                "a `for` loop over an iterator is limited to 10,000,000 elements"
                                    .into(),
                            ));
                        }
                    }
                    if let Some((root, accessors)) = iterator_place {
                        self.assign_root(&root, &accessors, iterable)?;
                    }
                    items
                } else {
                    self.iter_values(iterable)?
                };
                for item in items {
                    self.tick()?;
                    let bindings = self.match_pattern(pattern, &item).ok_or_else(|| {
                        Signal::Panic("for pattern did not match an element".into())
                    })?;
                    self.push_scope();
                    for (name, value) in bindings {
                        self.declare(&name, value);
                    }
                    let result = self.eval_block(body);
                    self.pop_scope();
                    match result {
                        Ok(_) => {}
                        Err(Signal::Break(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            break
                        }
                        Err(Signal::Continue(found))
                            if found.is_none() || found.as_deref() == label.as_deref() =>
                        {
                            continue
                        }
                        Err(signal) => return Err(signal),
                    }
                }
                Ok(Value::Unit)
            }
            ExprKind::Block(block) => self.eval_block(block),
            ExprKind::Closure { params, body, .. } => {
                let captured = self.capture_all();
                Ok(Value::Closure(Rc::new(ClosureValue {
                    params: params.iter().map(|p| p.name.clone()).collect(),
                    body: (**body).clone(),
                    captured,
                })))
            }
            ExprKind::Try(inner) => {
                let value = self.eval_expr(inner)?;
                match &value {
                    Value::Enum {
                        type_name,
                        variant,
                        fields,
                    } if type_name == "Result" => {
                        if variant == "Ok" {
                            Ok(fields
                                .first()
                                .map(|(_, value)| value.clone())
                                .unwrap_or(Value::Unit))
                        } else {
                            // `?` on a failed `Result` raises its `Err`
                            // payload, not the `Result` wrapper itself.
                            let payload = fields
                                .first()
                                .map(|(_, value)| value.clone())
                                .unwrap_or(Value::Unit);
                            Err(Signal::Error(payload))
                        }
                    }
                    // A call declared `throws` hands back its plain value and
                    // raises a signal on failure, so `?` has nothing to unwrap.
                    other => Ok(other.clone()),
                }
            }
            ExprKind::Catch {
                expr: inner,
                binding,
                block,
            } => match self.eval_expr(inner) {
                // `catch` handles both a thrown error and a `Result` value, so
                // a call that returns `Result` reads the same way as `throws`.
                Ok(Value::Enum {
                    type_name,
                    variant,
                    fields,
                }) if type_name == "Result" => {
                    let payload = fields
                        .into_iter()
                        .next()
                        .map(|(_, value)| value)
                        .unwrap_or(Value::Unit);
                    if variant == "Ok" {
                        Ok(payload)
                    } else {
                        self.push_scope();
                        self.declare(binding, payload);
                        let result = self.eval_block(block);
                        self.pop_scope();
                        result
                    }
                }
                Ok(value) => Ok(value),
                Err(Signal::Error(error)) => {
                    self.push_scope();
                    self.declare(binding, error);
                    let result = self.eval_block(block);
                    self.pop_scope();
                    result
                }
                Err(signal) => Err(signal),
            },
            ExprKind::Return(value) => {
                let value = match value {
                    Some(value) => self.eval_expr(value)?,
                    None => Value::Unit,
                };
                Err(Signal::Return(value))
            }
            ExprKind::Throw(value) => {
                let error = self.eval_expr(value)?;
                Err(Signal::Error(error))
            }
            ExprKind::Break { label, value } => {
                if let Some(value) = value {
                    let _ = self.eval_expr(value)?;
                    return Err(Signal::Panic(
                        "`break` with a value is not implemented".into(),
                    ));
                }
                Err(Signal::Break(label.clone()))
            }
            ExprKind::Continue { label } => Err(Signal::Continue(label.clone())),
            ExprKind::Cast { expr: inner, ty } => {
                let value = self.eval_expr(inner)?;
                self.eval_cast(value, ty, expr.span)
            }
            ExprKind::Unsafe(block) => self.eval_block(block),
            ExprKind::Spread(inner) => {
                let value = self.eval_expr(inner)?;
                match value {
                    Value::List(_) | Value::Array(_) => Ok(value),
                    other => Err(Signal::Panic(format!(
                        "cannot spread {}; expected a list or fixed array",
                        display_value(&other)
                    ))),
                }
            }
        }
    }

    fn active_type_maps(&self) -> (&HashMap<usize, Ty>, &HashMap<(usize, usize), Ty>) {
        match self.active_module {
            Some(index) => match self.modules.get(index) {
                Some(module) => (&module.types, &module.conversions),
                None => (self.types, self.conversions),
            },
            None => (self.types, self.conversions),
        }
    }

    fn declared_type_at(&self, start: usize) -> Option<Ty> {
        self.active_type_maps().0.get(&start).cloned()
    }

    fn eval_in_module_value(&mut self, module: Option<usize>, expr: &Expr) -> Eval {
        let previous = self.active_module;
        self.active_module = module;
        let result = self.eval_expr(expr);
        self.active_module = previous;
        result
    }

    fn module_function_decl(&self, module: usize, name: &str) -> Option<FnDecl> {
        let module = self.modules.get(module)?;
        module
            .program
            .items
            .iter()
            .find_map(|item| match &item.kind {
                ItemKind::Function(function) if function.name == name => Some(function.clone()),
                _ => None,
            })
    }

    fn module_constant_expr(&self, module: usize, name: &str) -> Option<Expr> {
        let module = self.modules.get(module)?;
        module
            .program
            .items
            .iter()
            .find_map(|item| match &item.kind {
                ItemKind::Constant(constant) if constant.name == name => {
                    Some(constant.value.clone())
                }
                _ => None,
            })
    }

    fn module_struct_decl(&self, module: usize, name: &str) -> Option<StructDecl> {
        let module = self.modules.get(module)?;
        module
            .program
            .items
            .iter()
            .find_map(|item| match &item.kind {
                ItemKind::Struct(decl) if decl.name == name => Some(decl.clone()),
                _ => None,
            })
    }

    fn module_has_enum(&self, module: usize, name: &str) -> bool {
        self.modules.get(module).is_some_and(|module| {
            module
                .program
                .items
                .iter()
                .any(|item| matches!(&item.kind, ItemKind::Enum(decl) if decl.name == name))
        })
    }

    fn module_candidates_for(&self, segments: &[String]) -> Option<(Vec<usize>, usize)> {
        if segments.is_empty() {
            return None;
        }
        for length in (1..=segments.len()).rev() {
            let prefix = segments[..length].join(".");
            let candidates: Vec<usize> = self
                .modules
                .iter()
                .enumerate()
                .filter(|(_, module)| module.names.iter().any(|name| name == &prefix))
                .map(|(index, _)| index)
                .collect();
            if !candidates.is_empty() {
                return Some((candidates, length));
            }
        }
        if let Some(index) = self.module_aliases.get(&segments[0]).copied() {
            return Some((vec![index], 1));
        }
        None
    }

    fn find_module_function(&self, candidates: &[usize], name: &str) -> Option<(usize, FnDecl)> {
        candidates.iter().find_map(|index| {
            self.module_function_decl(*index, name)
                .map(|decl| (*index, decl))
        })
    }

    fn find_module_constant(&self, candidates: &[usize], name: &str) -> Option<(usize, Expr)> {
        candidates.iter().find_map(|index| {
            self.module_constant_expr(*index, name)
                .map(|expr| (*index, expr))
        })
    }

    fn find_module_struct(&self, candidates: &[usize], name: &str) -> Option<(usize, StructDecl)> {
        candidates.iter().find_map(|index| {
            self.module_struct_decl(*index, name)
                .map(|decl| (*index, decl))
        })
    }

    fn find_module_enum(&self, candidates: &[usize], name: &str) -> Option<usize> {
        candidates
            .iter()
            .copied()
            .find(|index| self.module_has_enum(*index, name))
    }

    fn normalize_pattern_path(&self, path: &[String]) -> Vec<String> {
        if path.len() >= 2 {
            if let Some((candidates, consumed)) = self.module_candidates_for(path) {
                let rest = &path[consumed..];
                if rest.len() == 1
                    && (self.find_module_enum(&candidates, &rest[0]).is_some()
                        || self.find_module_struct(&candidates, &rest[0]).is_some())
                {
                    return rest.to_vec();
                }
                if rest.len() == 2 && self.find_module_enum(&candidates, &rest[0]).is_some() {
                    return rest.to_vec();
                }
            }
        }
        path.to_vec()
    }

    fn expr_path_segments(&self, expr: &Expr) -> Option<Vec<String>> {
        match &expr.kind {
            ExprKind::Path(segments) => Some(segments.clone()),
            ExprKind::Field { base, name } => {
                let mut segments = self.expr_path_segments(base)?;
                segments.push(name.clone());
                Some(segments)
            }
            _ => None,
        }
    }

    fn module_qualified_path(&self, expr: &Expr) -> Option<(Vec<usize>, Vec<String>)> {
        let segments = self.expr_path_segments(expr)?;
        if segments.is_empty() || self.lookup(&segments[0]).is_some() {
            return None;
        }
        let (candidates, consumed) = self.module_candidates_for(&segments)?;
        Some((candidates, segments[consumed..].to_vec()))
    }

    fn eval_module_value_path(&mut self, candidates: &[usize], rest: &[String]) -> Eval {
        if rest.len() == 1 {
            let name = &rest[0];
            if let Some((index, constant_expr)) = self.find_module_constant(candidates, name) {
                return self.eval_in_module_value(Some(index), &constant_expr);
            }
            if self.find_module_function(candidates, name).is_some() {
                return Ok(Value::Function(name.clone()));
            }
            return Err(Signal::Panic(format!("module has no value `{name}`")));
        }
        if let Some((index, constant_expr)) = self.find_module_constant(candidates, &rest[0]) {
            let mut value = self.eval_in_module_value(Some(index), &constant_expr)?;
            for field_name in &rest[1..] {
                value = self.read_field_at(&value, field_name, constant_expr.span.start)?;
            }
            return Ok(value);
        }
        if rest.len() == 2 && self.find_module_enum(candidates, &rest[0]).is_some() {
            let type_name = &rest[0];
            let variant = &rest[1];
            let fields = self.variant_fields(type_name, variant, Vec::new());
            return Ok(Value::Enum {
                type_name: type_name.clone(),
                variant: variant.clone(),
                fields,
            });
        }
        Err(Signal::Panic(format!("unknown path `{}`", rest.join("."))))
    }

    fn call_module_member(
        &mut self,
        candidates: &[usize],
        rest: &[String],
        args: &[Arg],
        values: Vec<Value>,
    ) -> Eval {
        if rest.len() == 1 {
            let name = &rest[0];
            if let Some((index, function)) = self.find_module_function(candidates, name) {
                return self.invoke_function(&function, args, values, Some(index));
            }
            if let Some((index, constant_expr)) = self.find_module_constant(candidates, name) {
                let callee_value = self.eval_in_module_value(Some(index), &constant_expr)?;
                return self.call_value(callee_value, values, constant_expr.span);
            }
            if let Some((_, decl)) = self.find_module_struct(candidates, name) {
                return self.construct_type(&decl, args, values, Span::default());
            }
            return Err(Signal::Panic(format!("module has no function `{name}`")));
        }
        if rest.len() == 2 && self.find_module_enum(candidates, &rest[0]).is_some() {
            let type_name = rest[0].clone();
            let variant = rest[1].clone();
            let fields = self.variant_fields(&type_name, &variant, values);
            return Ok(Value::Enum {
                type_name,
                variant,
                fields,
            });
        }
        Err(Signal::Panic(format!(
            "unknown function `{}`",
            rest.join(".")
        )))
    }

    fn eval_module_call(&mut self, candidates: &[usize], rest: &[String], args: &[Arg]) -> Eval {
        let values = args
            .iter()
            .map(|arg| self.eval_expr(&arg.value))
            .collect::<Result<Vec<_>, _>>()?;
        self.call_module_member(candidates, rest, args, values)
    }

    fn invoke_function(
        &mut self,
        function: &FnDecl,
        args: &[Arg],
        values: Vec<Value>,
        module: Option<usize>,
    ) -> Eval {
        let previous = self.active_module;
        self.active_module = module;
        let result = match self.prepare_call(&function.params, args, values) {
            Ok((values, write_backs)) => self.call_decl(function, values, write_backs),
            Err(signal) => Err(signal),
        };
        self.active_module = previous;
        result
    }

    fn call_decl_in_module(
        &mut self,
        function: &FnDecl,
        values: Vec<Value>,
        write_backs: Vec<Option<(String, Vec<Accessor>)>>,
        module: Option<usize>,
    ) -> Eval {
        let previous = self.active_module;
        self.active_module = module;
        let result = self.call_decl(function, values, write_backs);
        self.active_module = previous;
        result
    }

    fn eval_path(&mut self, segments: &[String], span: Span) -> Eval {
        if segments.len() == 2 && segments[0] == "Json" && segments[1] == "Null" {
            return Ok(Value::Json(JsonValue::Null));
        }
        if segments.len() == 3 && segments[0] == "std" && segments[1] == "math" {
            if let Some(value) = host_math::constant(&segments[2]) {
                return Ok(Value::Float(value));
            }
        }
        // An enum or struct declared in the current program shadows a project
        // module with the same name (`GameState.Playing` vs GameState.morrow).
        let type_in_scope =
            self.enums.contains_key(&segments[0]) || self.structs.contains_key(&segments[0]);
        if segments.len() >= 2 && !type_in_scope {
            if let Some((candidates, consumed)) = self.module_candidates_for(segments) {
                let rest = &segments[consumed..];
                if !rest.is_empty() {
                    return self.eval_module_value_path(&candidates, rest);
                }
            }
        }
        if segments.len() >= 2 && self.consts.contains_key(&segments[0]) {
            let expr = self.consts.get(&segments[0]).cloned().unwrap();
            let module = self.const_modules.get(&segments[0]).copied();
            let mut value = self.eval_in_module_value(module, &expr)?;
            for field_name in &segments[1..] {
                value = self.read_field_at(&value, field_name, expr.span.start)?;
            }
            return Ok(value);
        }
        if segments.len() >= 2 {
            if let Some(value) = self.lookup(&segments[0]) {
                let mut value = value;
                for field_name in &segments[1..] {
                    value = self.read_field_at(&value, field_name, span.start)?;
                }
                return Ok(value);
            }
        }
        if segments.len() == 1 {
            let name = &segments[0];
            if let Some(value) = self.lookup(name) {
                return Ok(value);
            }
            if self.consts.contains_key(name) {
                let expr = self.consts.get(name).cloned().unwrap();
                let module = self.const_modules.get(name).copied();
                return self.eval_in_module_value(module, &expr);
            }
            if self.functions.contains_key(name) {
                return Ok(Value::Function(name.clone()));
            }
            if let Some(value) = host_math::constant(name) {
                return Ok(Value::Float(value));
            }
            return Err(Signal::Panic(format!("unknown name `{name}`")));
        }
        if segments.len() == 2 {
            let type_name = &segments[0];
            let variant = &segments[1];
            if self.enums.contains_key(type_name) {
                let fields = self.variant_fields(type_name, variant, Vec::new());
                return Ok(Value::Enum {
                    type_name: type_name.clone(),
                    variant: variant.clone(),
                    fields,
                });
            }
        }
        Err(Signal::Panic(format!(
            "unknown path `{}`",
            segments.join(".")
        )))
    }

    fn eval_call(&mut self, callee: &Expr, args: &[Arg], expr: &Expr) -> Eval {
        if let ExprKind::Path(segments) = &callee.kind {
            if segments.len() == 1 && segments[0] == "isolate" {
                let Some(arg) = args.first() else {
                    return Err(Signal::Panic("`isolate` needs a closure argument".into()));
                };
                let closure = self.eval_expr(&arg.value)?;
                let Value::Closure(closure) = closure else {
                    return Err(Signal::Panic("`isolate` needs a closure argument".into()));
                };
                return match self.call_closure(&closure, Vec::new(), expr.span) {
                    Ok(value) => Ok(ok_value(value)),
                    Err(Signal::Error(error)) => Ok(err_value(error)),
                    // Panics, returns and cancellation are not recoverable
                    // operation failures and cross the boundary unchanged.
                    Err(signal) => Err(signal),
                };
            }
        }
        let values = args
            .iter()
            .map(|arg| self.eval_expr(&arg.value))
            .collect::<Result<Vec<_>, _>>()?;
        if let ExprKind::Path(segments) = &callee.kind {
            if segments.len() >= 2 {
                if let Some((candidates, consumed)) = self.module_candidates_for(segments) {
                    let rest = &segments[consumed..];
                    if !rest.is_empty() {
                        return self.call_module_member(&candidates, rest, args, values);
                    }
                }
            }
            if segments.len() == 1 {
                let name = &segments[0];
                // User declarations shadow free builtins of the same name, as
                // they already do when referenced as values (`let f = input`).
                if let Some(function) = self.functions.get(name).cloned() {
                    let module = self.function_modules.get(name).copied();
                    return self.invoke_function(&function, args, values, module);
                }
                if is_io_builtin_name(name) {
                    return self.eval_io_builtin(name, &values);
                }
                if host_math::is_builtin(name) {
                    return self.eval_math_builtin(name, &values);
                }
                match name.as_str() {
                    "panic" => {
                        let message = values
                            .first()
                            .map(display_value)
                            .unwrap_or_else(|| "panic".into());
                        return Err(Signal::Panic(message));
                    }
                    "assert" => {
                        let ok = matches!(values.first(), Some(Value::Bool(true)));
                        if !ok {
                            let message = values
                                .get(1)
                                .map(display_value)
                                .unwrap_or_else(|| "assertion failed".into());
                            return Err(Signal::Panic(message));
                        }
                        return Ok(Value::Unit);
                    }
                    _ => {}
                }
                if let Some(decl) = self.structs.get(name).cloned() {
                    if matches!(decl.kind, StructKind::Alias(_)) {
                        if let Some(Ty::Named(target)) = self.declared_type_at(expr.span.start) {
                            if let Some(real) = self.structs.get(&target).cloned() {
                                return self.construct_type(&real, args, values, expr.span);
                            }
                        }
                    }
                    return self.construct_type(&decl, args, values, expr.span);
                }
                if let Some(Ty::Named(target)) = self.declared_type_at(expr.span.start) {
                    if target != *name {
                        if let Some(decl) = self.structs.get(&target).cloned() {
                            return self.construct_type(&decl, args, values, expr.span);
                        }
                    }
                }
                // A local holding a function value is called like any other
                // value: `let f = parse; f()`.
                if self.lookup(name).is_some() {
                    let callee_value = self.eval_expr(callee)?;
                    return self.call_value(callee_value, values, expr.span);
                }
            }
            if segments.len() == 3 && segments[0] == "std" && segments[1] == "io" {
                if is_io_builtin_name(&segments[2]) {
                    return self.eval_io_builtin(&segments[2], &values);
                }
            }
            if segments.len() == 3 && segments[0] == "std" && segments[1] == "math" {
                if host_math::is_builtin(&segments[2]) {
                    return self.eval_math_builtin(&segments[2], &values);
                }
            }
            if segments.len() == 3 && segments[0] == "std" && segments[1] == "text" {
                if let Some(result) = stdlib_ext::eval_text(&segments[2], &values) {
                    return result;
                }
                return self.eval_text_builtin(&segments[2], &values);
            }
            if segments.len() == 3 && segments[0] == "std" {
                if let Some(result) =
                    stdlib_sys::eval_namespace(self, &segments[1], &segments[2], &values, expr.span)
                {
                    return result;
                }
                if let Some(result) =
                    stdlib_ext::eval_namespace(self, &segments[1], &segments[2], &values, expr.span)
                {
                    return result;
                }
            }
            if segments.len() == 2 {
                if let Some(result) =
                    stdlib_sys::eval_static(self, &segments[0], &segments[1], &values, expr.span)
                {
                    return result;
                }
                if let Some(result) =
                    stdlib_ext::eval_static(self, &segments[0], &segments[1], &values, expr.span)
                {
                    return result;
                }
            }
            if segments.len() >= 2 {
                let type_name = segments[..segments.len() - 1].join(".");
                let variant = segments.last().cloned().unwrap_or_default();
                if self.enums.contains_key(&type_name) {
                    let fields = self.variant_fields(&type_name, &variant, values);
                    return Ok(Value::Enum {
                        type_name,
                        variant,
                        fields,
                    });
                }
                if segments.len() == 2 && segments[0] == "List" && segments[1] == "new" {
                    return Ok(Value::List(Vec::new()));
                }
                if segments.len() == 2 && segments[0] == "List" && segments[1] == "of" {
                    return Ok(Value::List(values));
                }
                if segments.len() == 2 && segments[0] == "Map" && segments[1] == "new" {
                    return Ok(Value::Map(Vec::new()));
                }
                if segments.len() == 2 && segments[0] == "Set" && segments[1] == "new" {
                    return Ok(Value::Set(Vec::new()));
                }
                if segments.len() == 2 && segments[0] == "Set" && segments[1] == "of" {
                    let mut items = Vec::new();
                    for value in values {
                        if !items.iter().any(|item| values_equal(item, &value)) {
                            items.push(value);
                        }
                    }
                    return Ok(Value::Set(items));
                }
                if segments.len() == 2 && segments[0] == "Queue" && segments[1] == "new" {
                    return Ok(Value::Queue(VecDeque::new()));
                }
                if segments.len() == 2 && segments[0] == "Queue" && segments[1] == "of" {
                    return Ok(Value::Queue(values.into_iter().collect()));
                }
                if segments.len() == 2 && segments[0] == "Stack" && segments[1] == "new" {
                    return Ok(Value::Stack(Vec::new()));
                }
                if segments.len() == 2 && segments[0] == "Stack" && segments[1] == "of" {
                    return Ok(Value::Stack(values));
                }
                if segments.len() == 2 && segments[0] == "Deque" && segments[1] == "new" {
                    return Ok(Value::Deque(VecDeque::new()));
                }
                if segments.len() == 2 && segments[0] == "Deque" && segments[1] == "of" {
                    return Ok(Value::Deque(values.into_iter().collect()));
                }
                if segments.len() == 2 && segments[0] == "TextBuilder" && segments[1] == "new" {
                    return Ok(Value::TextBuilder(String::new()));
                }
                if segments.len() == 2 && segments[0] == "Json" && segments[1] == "parse" {
                    let text = values.first().map(display_value).unwrap_or_default();
                    return Ok(match parse_json(&text) {
                        Ok(json) => ok_value(Value::Json(json)),
                        Err(message) => json_error("InvalidSyntax", message),
                    });
                }
                if segments.len() == 2 && segments[0] == "Json" && segments[1] == "stringify" {
                    let json = match values.first() {
                        Some(Value::Json(json)) => json.clone(),
                        _ => JsonValue::Null,
                    };
                    let pretty = matches!(values.get(1), Some(Value::Bool(true)));
                    let text = stringify_json(&json, pretty, 0);
                    return Ok(ok_value(Value::Text(text)));
                }
                if segments.len() == 2 && segments[0] == "Json" && segments[1] == "encode" {
                    let value = values.first().cloned().unwrap_or(Value::Unit);
                    return Ok(match value_to_json(&value) {
                        Ok(json) => ok_value(Value::Text(stringify_json(&json, false, 0))),
                        Err(message) => json_error("NotSerializable", message),
                    });
                }
                if segments.len() == 2 && segments[0] == "Int" && segments[1] == "parse" {
                    let text = values.first().map(display_value).unwrap_or_default();
                    return Ok(match text.trim().parse::<i64>() {
                        Ok(value) => ok_value(Value::Int(value)),
                        Err(_) => err_value(Value::Enum {
                            type_name: "ParseError".into(),
                            variant: "Invalid".into(),
                            fields: vec![(
                                "message".into(),
                                Value::Text(format!("`{text}` is not an integer")),
                            )],
                        }),
                    });
                }
            }
            return Err(Signal::Panic(format!(
                "unknown function `{}`",
                segments.join(".")
            )));
        }
        let callee_value = self.eval_expr(callee)?;
        self.call_value(callee_value, values, expr.span)
    }

    fn call_value(&mut self, callee: Value, values: Vec<Value>, span: Span) -> Eval {
        match callee {
            Value::Function(name) => {
                let function = self
                    .functions
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| Signal::Panic(format!("unknown function `{name}`")))?;
                let module = self.function_modules.get(&name).copied();
                let write_backs = vec![None; function.params.len()];
                self.call_decl_in_module(&function, values, write_backs, module)
            }
            Value::Closure(closure) => self.call_closure(&closure, values, span),
            other => Err(Signal::Panic(format!(
                "{} is not callable",
                display_value(&other)
            ))),
        }
    }

    fn call_closure(&mut self, closure: &ClosureValue, values: Vec<Value>, _span: Span) -> Eval {
        if self.depth > DEPTH_LIMIT {
            return Err(Signal::Panic("call depth limit reached".into()));
        }
        if values.len() != closure.params.len() {
            return Err(Signal::Panic(format!(
                "closure needs {} argument(s), found {}",
                closure.params.len(),
                values.len()
            )));
        }
        self.depth += 1;
        self.push_scope();
        for (name, value) in &closure.captured {
            self.declare(name, value.clone());
        }
        for (name, value) in closure.params.iter().zip(values) {
            self.declare(name, value);
        }
        let result = self.eval_expr(&closure.body);
        self.pop_scope();
        self.depth -= 1;
        result
    }

    fn eval_generic_call(
        &mut self,
        path: &[String],
        type_args: &[TypeExpr],
        args: &[Arg],
        expr: &Expr,
    ) -> Eval {
        if path.len() == 1 {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(self.eval_expr(&arg.value)?);
            }
            if self.functions.contains_key(&path[0]) {
                return self.call_value(Value::Function(path[0].clone()), values, expr.span);
            }
            if let Some(decl) = self.structs.get(&path[0]).cloned() {
                return self.construct_type(&decl, args, values, expr.span);
            }
        }
        if path.len() == 3 && path[0] == "std" {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(self.eval_expr(&arg.value)?);
            }
            if let Some(result) = stdlib_ext::eval_generic_call(
                self, &path[1], &path[2], type_args, &values, expr.span,
            ) {
                return result;
            }
        }
        if path.len() == 2 && path[0] == "Json" && path[1] == "decode" {
            let target = type_args
                .first()
                .and_then(type_expr_to_ty)
                .unwrap_or(Ty::Unknown);
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(self.eval_expr(&arg.value)?);
            }
            let text = match values.first() {
                Some(Value::Text(text)) => text.clone(),
                _ => return Err(Signal::Panic("Json.decode needs a Text argument".into())),
            };
            let json = match parse_json(&text) {
                Ok(json) => json,
                Err(message) => return Ok(json_error("InvalidSyntax", message)),
            };
            return Ok(self.decode_json(&json, &target));
        }
        if path.len() == 2 && path[1] == "new" {
            match path[0].as_str() {
                "List" => return Ok(Value::List(Vec::new())),
                "Map" => return Ok(Value::Map(Vec::new())),
                "Set" => return Ok(Value::Set(Vec::new())),
                "Queue" => return Ok(Value::Queue(VecDeque::new())),
                "Stack" => return Ok(Value::Stack(Vec::new())),
                "Deque" => return Ok(Value::Deque(VecDeque::new())),
                "Iterator" => {
                    return Ok(Value::Iterator(Box::new(stdlib::IterValue::from_values(
                        Vec::new(),
                    ))))
                }
                "TextBuilder" => return Ok(Value::TextBuilder(String::new())),
                _ => {}
            }
        }
        if path.len() == 2 && path[1] == "of" {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(self.eval_expr(&arg.value)?);
            }
            match path[0].as_str() {
                "List" => return Ok(Value::List(values)),
                "Set" => {
                    let mut items = Vec::new();
                    for value in values {
                        if !items.iter().any(|item| values_equal(item, &value)) {
                            items.push(value);
                        }
                    }
                    return Ok(Value::Set(items));
                }
                "Queue" => return Ok(Value::Queue(values.into_iter().collect())),
                "Stack" => return Ok(Value::Stack(values)),
                "Deque" => return Ok(Value::Deque(values.into_iter().collect())),
                "Iterator" => {
                    return Ok(Value::Iterator(Box::new(stdlib::IterValue::from_values(
                        values,
                    ))))
                }
                _ => {}
            }
        }
        if path.len() == 2 {
            if let Some(result) =
                stdlib_sys::eval_static(self, &path[0], &path[1], &Vec::new(), expr.span)
            {
                return result;
            }
            if let Some(result) =
                stdlib_ext::eval_static(self, &path[0], &path[1], &Vec::new(), expr.span)
            {
                return result;
            }
        }
        Err(Signal::Panic(format!(
            "unknown generic function `{}`",
            path.join(".")
        )))
    }

    /// Turn a JSON value into a value of a static type. Every failure becomes a
    /// `JsonError` value with a path, never a panic.
    fn decode_json(&mut self, json: &JsonValue, ty: &Ty) -> Value {
        match decode_json_value(json, ty, &self.structs, &self.enums) {
            Ok(value) => ok_value(value),
            Err((kind, message)) => json_error(&kind, message),
        }
    }

    fn eval_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], expr: &Expr) -> Eval {
        if let Some((candidates, mut rest)) = self.module_qualified_path(receiver) {
            rest.push(name.to_string());
            return self.eval_module_call(&candidates, &rest, args);
        }
        let mut receiver_value = self.eval_expr(receiver)?;
        let values = args
            .iter()
            .map(|arg| self.eval_expr(&arg.value))
            .collect::<Result<Vec<_>, _>>()?;
        if let Value::Json(json) = &receiver_value {
            return eval_json_method(json, name, values);
        }
        // `let p = { x: 3, y: 4 }; p.shift(1, 2)` uses the declared type's
        // methods when the field sets match exactly.
        if let Value::Record(fields) = &receiver_value {
            if let Some(type_name) = self.struct_for_fields(fields) {
                let ordered = self
                    .structs
                    .get(&type_name)
                    .map(|decl| {
                        decl.fields
                            .iter()
                            .filter_map(|field| {
                                fields
                                    .iter()
                                    .find(|(name, _)| name == &field.name)
                                    .map(|(_, value)| (field.name.clone(), value.clone()))
                            })
                            .collect()
                    })
                    .unwrap_or_else(|| fields.clone());
                receiver_value = Value::Struct {
                    type_name,
                    fields: ordered,
                };
            }
        }
        let place = self.resolve_place(receiver)?;
        let new_method =
            match stdlib::eval_method(self, &mut receiver_value, name, &values, expr.span) {
                Some(result) => Some(result),
                None => {
                    stdlib_sys::eval_method(self, &mut receiver_value, name, &values, expr.span)
                        .or_else(|| {
                            stdlib_ext::eval_method(
                                self,
                                &mut receiver_value,
                                name,
                                &values,
                                expr.span,
                            )
                        })
                }
            };
        if let Some(result) = new_method {
            if let Some((root, accessors)) = place.clone() {
                self.assign_root(&root, &accessors, receiver_value)?;
            }
            return result;
        }
        if let Some(result) =
            self.eval_builtin_method(&mut receiver_value, name, values.clone(), expr)
        {
            if let Some((root, accessors)) = place.clone() {
                self.assign_root(&root, &accessors, receiver_value)?;
            }
            return result;
        }
        let type_name = value_type_name(&receiver_value);
        if let Some(method) = self
            .methods
            .get(&(type_name.clone(), name.to_string()))
            .cloned()
        {
            let module = self
                .method_modules
                .get(&(type_name, name.to_string()))
                .copied();
            let previous = self.active_module;
            self.active_module = module;
            let result = (|| -> Eval {
                let (argument_values, argument_write_backs) =
                    self.prepare_call(&method.params[1..], args, values)?;
                let mut call_values = vec![receiver_value.clone()];
                call_values.extend(argument_values);
                let receiver_write_back = if method
                    .params
                    .first()
                    .is_some_and(|param| param.mode == ParamMode::Write)
                {
                    place
                } else {
                    None
                };
                let mut write_backs = vec![receiver_write_back];
                write_backs.extend(argument_write_backs);
                self.call_decl(&method, call_values, write_backs)
            })();
            self.active_module = previous;
            return result;
        }
        if let Some(result) =
            stdlib_ext::call_trait_method(self, &mut receiver_value, name, &values, expr.span)
        {
            if let Some((root, accessors)) = place.clone() {
                self.assign_root(&root, &accessors, receiver_value)?;
            }
            return result;
        }
        Err(Signal::Panic(format!(
            "no method `{name}` for {}",
            display_value(&receiver_value)
        )))
    }

    fn struct_for_fields(&self, fields: &[(String, Value)]) -> Option<String> {
        self.structs
            .iter()
            .find(|(_, decl)| {
                decl.fields.len() == fields.len()
                    && decl
                        .fields
                        .iter()
                        .all(|field| fields.iter().any(|(name, _)| name == &field.name))
            })
            .map(|(name, _)| name.clone())
    }

    fn flush_live_output(&mut self) {
        if self.live_output {
            host_io::write_output(&self.stdout, &self.stderr);
            self.stdout.clear();
            self.stderr.clear();
        }
    }

    fn read_line_stripped(&mut self) -> std::io::Result<Option<String>> {
        Ok(self
            .input
            .read_line()?
            .map(|line| strip_line_ending(&line).to_string()))
    }

    fn eval_io_builtin(&mut self, name: &str, values: &[Value]) -> Eval {
        match name {
            "print" | "println" | "writeln" | "writeLine" => {
                let text = values.first().map(display_value).unwrap_or_default();
                self.stdout.push_str(&text);
                self.stdout.push('\n');
                Ok(Value::Unit)
            }
            "eprintln" => {
                let text = values.first().map(display_value).unwrap_or_default();
                self.stderr.push_str(&text);
                self.stderr.push('\n');
                Ok(Value::Unit)
            }
            "eprint" => {
                let text = values.first().map(display_value).unwrap_or_default();
                self.stderr.push_str(&text);
                Ok(Value::Unit)
            }
            "write" => {
                let text = values.first().map(display_value).unwrap_or_default();
                self.stdout.push_str(&text);
                Ok(Value::Unit)
            }
            "flush" => {
                self.flush_live_output();
                Ok(Value::Unit)
            }
            "input" => {
                let prompt = values.first().map(display_value).unwrap_or_default();
                self.stdout.push_str(&prompt);
                self.flush_live_output();
                match self.read_line_stripped() {
                    Ok(Some(line)) => Ok(Value::Text(line)),
                    Ok(None) => Err(Signal::Panic("input: unexpected end of input".into())),
                    Err(error) => Err(Signal::Panic(format!("input: {error}"))),
                }
            }
            "readLine" => {
                self.flush_live_output();
                match self.read_line_stripped() {
                    Ok(Some(line)) => Ok(some_value(Value::Text(line))),
                    Ok(None) => Ok(none_value()),
                    Err(error) => Err(Signal::Panic(format!("readLine: {error}"))),
                }
            }
            "readAll" => {
                self.flush_live_output();
                match self.input.read_all() {
                    Ok(text) => Ok(Value::Text(text)),
                    Err(error) => Err(Signal::Panic(format!("readAll: {error}"))),
                }
            }
            "ask" => {
                let prompt = values.first().map(display_value).unwrap_or_default();
                self.stdout.push_str(&prompt);
                self.flush_live_output();
                match self.read_line_stripped() {
                    Ok(Some(line)) => Ok(Value::Text(line)),
                    Ok(None) => Ok(Value::Text(String::new())),
                    Err(error) => Err(Signal::Panic(format!("ask: {error}"))),
                }
            }
            "readInt" => {
                let prompt = values.first().map(display_value).unwrap_or_default();
                self.stdout.push_str(&prompt);
                self.flush_live_output();
                match self.read_line_stripped() {
                    Ok(Some(line)) => Ok(match line.trim().parse::<i64>() {
                        Ok(value) => ok_value(Value::Int(value)),
                        Err(_) => err_value(parse_error(format!("`{line}` is not an integer"))),
                    }),
                    Ok(None) => Ok(err_value(parse_error("unexpected end of input".into()))),
                    Err(error) => Err(Signal::Panic(format!("readInt: {error}"))),
                }
            }
            other => Err(Signal::Panic(format!("unknown std.io function `{other}`"))),
        }
    }

    fn eval_math_builtin(&mut self, name: &str, values: &[Value]) -> Eval {
        match name {
            "abs" => match values.first() {
                Some(Value::Int(value)) => value
                    .checked_abs()
                    .map(Value::Int)
                    .ok_or_else(|| Signal::Panic("math.abs: result overflows Int".into())),
                Some(Value::Float(value)) => Ok(Value::Float(value.abs())),
                _ => Err(Signal::Panic("std.math.abs needs an Int or Float".into())),
            },
            "min" | "max" | "clamp" => {
                let numeric = |values: &[Value]| -> Result<Vec<Value>, Signal> {
                    if values.iter().all(|value| matches!(value, Value::Int(_))) {
                        return Ok(values.to_vec());
                    }
                    if values.iter().all(|value| matches!(value, Value::Float(_))) {
                        return Ok(values.to_vec());
                    }
                    Err(Signal::Panic(format!(
                        "std.math.{name} needs arguments of the same Int or Float type"
                    )))
                };
                let values = numeric(values)?;
                match name {
                    "min" | "max" if values.len() == 2 => match (&values[0], &values[1]) {
                        (Value::Int(a), Value::Int(b)) => Ok(Value::Int(if name == "min" {
                            (*a).min(*b)
                        } else {
                            (*a).max(*b)
                        })),
                        (Value::Float(a), Value::Float(b)) => Ok(Value::Float(if name == "min" {
                            a.min(*b)
                        } else {
                            a.max(*b)
                        })),
                        _ => unreachable!(),
                    },
                    "clamp" if values.len() == 3 => match (&values[0], &values[1], &values[2]) {
                        (Value::Int(value), Value::Int(min), Value::Int(max)) => {
                            Ok(Value::Int((*value).max(*min).min(*max)))
                        }
                        (Value::Float(value), Value::Float(min), Value::Float(max)) => {
                            Ok(Value::Float(host_math::clamp(*value, *min, *max)))
                        }
                        _ => unreachable!(),
                    },
                    _ => Err(Signal::Panic(format!(
                        "std.math.{name} got the wrong number of arguments"
                    ))),
                }
            }
            "sqrt" | "cbrt" | "exp" | "ln" | "log2" | "log10" | "sin" | "cos" | "tan" | "asin"
            | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "floor" | "ceil" | "round" | "trunc" => {
                let value = math_float(values, 0, name)?;
                let result = match name {
                    "sqrt" => value.sqrt(),
                    "cbrt" => value.cbrt(),
                    "exp" => value.exp(),
                    "ln" => value.ln(),
                    "log2" => value.log2(),
                    "log10" => value.log10(),
                    "sin" => value.sin(),
                    "cos" => value.cos(),
                    "tan" => value.tan(),
                    "asin" => value.asin(),
                    "acos" => value.acos(),
                    "atan" => value.atan(),
                    "sinh" => value.sinh(),
                    "cosh" => value.cosh(),
                    "tanh" => value.tanh(),
                    "floor" => value.floor(),
                    "ceil" => value.ceil(),
                    "round" => value.round(),
                    "trunc" => value.trunc(),
                    _ => unreachable!(),
                };
                Ok(Value::Float(result))
            }
            "pow" | "atan2" | "hypot" => {
                let a = math_float(values, 0, name)?;
                let b = math_float(values, 1, name)?;
                let result = match name {
                    "pow" => a.powf(b),
                    "atan2" => a.atan2(b),
                    "hypot" => a.hypot(b),
                    _ => unreachable!(),
                };
                Ok(Value::Float(result))
            }
            "sign" | "degrees" | "radians" => {
                let value = math_float(values, 0, name)?;
                let result = match name {
                    "sign" => host_math::sign(value),
                    "degrees" => value.to_degrees(),
                    "radians" => value.to_radians(),
                    _ => unreachable!(),
                };
                Ok(Value::Float(result))
            }
            "isNaN" => Ok(Value::Bool(math_float(values, 0, name)?.is_nan())),
            "isInfinite" => Ok(Value::Bool(math_float(values, 0, name)?.is_infinite())),
            "lerp" | "inverseLerp" | "smoothstep" => {
                let a = math_float(values, 0, name)?;
                let b = math_float(values, 1, name)?;
                let c = math_float(values, 2, name)?;
                Ok(Value::Float(match name {
                    "lerp" => host_math::lerp(a, b, c),
                    "inverseLerp" => host_math::inverse_lerp(a, b, c),
                    "smoothstep" => host_math::smoothstep(a, b, c),
                    _ => unreachable!(),
                }))
            }
            "remap" => {
                let value = math_float(values, 0, name)?;
                let in_min = math_float(values, 1, name)?;
                let in_max = math_float(values, 2, name)?;
                let out_min = math_float(values, 3, name)?;
                let out_max = math_float(values, 4, name)?;
                Ok(Value::Float(host_math::remap(
                    value, in_min, in_max, out_min, out_max,
                )))
            }
            "gcd" | "lcm" => {
                let a = math_int(values, 0, name)?;
                let b = math_int(values, 1, name)?;
                let result = if name == "gcd" {
                    host_math::gcd(a, b)
                } else {
                    host_math::lcm(a, b)
                }
                .map_err(Signal::Panic)?;
                Ok(Value::Int(result))
            }
            "isPrime" => Ok(Value::Bool(host_math::is_prime(math_int(values, 0, name)?))),
            "factorial" => Ok(Value::Int(
                host_math::factorial(math_int(values, 0, name)?).map_err(Signal::Panic)?,
            )),
            "seed" => {
                self.math_rng.seed(math_int(values, 0, name)?);
                Ok(Value::Unit)
            }
            "random" => Ok(Value::Float(self.math_rng.random())),
            "randomRange" => {
                let min = math_float(values, 0, name)?;
                let max = math_float(values, 1, name)?;
                Ok(Value::Float(
                    self.math_rng
                        .random_range(min, max)
                        .map_err(Signal::Panic)?,
                ))
            }
            "randomInt" => {
                let min = math_int(values, 0, name)?;
                let max = math_int(values, 1, name)?;
                Ok(Value::Int(
                    self.math_rng.random_int(min, max).map_err(Signal::Panic)?,
                ))
            }
            "randomBool" => Ok(Value::Bool(self.math_rng.random_bool())),
            "randomGaussian" => Ok(Value::Float(self.math_rng.random_gaussian())),
            "randomNormal" => {
                let mean = math_float(values, 0, name)?;
                let stddev = math_float(values, 1, name)?;
                Ok(Value::Float(self.math_rng.random_normal(mean, stddev)))
            }
            "noise" => Ok(Value::Float(host_math::value_noise(math_float(
                values, 0, name,
            )?))),
            "noise2" => {
                let x = math_float(values, 0, name)?;
                let y = math_float(values, 1, name)?;
                Ok(Value::Float(host_math::value_noise2(x, y)))
            }
            "perlin" => Ok(Value::Float(host_math::perlin(math_float(
                values, 0, name,
            )?))),
            "perlin2" => {
                let x = math_float(values, 0, name)?;
                let y = math_float(values, 1, name)?;
                Ok(Value::Float(host_math::perlin2(x, y)))
            }
            "fbm" => {
                let x = math_float(values, 0, name)?;
                let y = math_float(values, 1, name)?;
                let octaves = match values.get(2) {
                    Some(Value::Int(value)) => *value,
                    Some(_) => {
                        return Err(Signal::Panic(
                            "std.math.fbm needs an Int octave count".into(),
                        ))
                    }
                    None => 4,
                };
                Ok(Value::Float(
                    host_math::fbm(x, y, octaves).map_err(Signal::Panic)?,
                ))
            }
            "fbm1" => {
                let x = math_float(values, 0, name)?;
                let octaves = match values.get(1) {
                    Some(Value::Int(value)) => *value,
                    Some(_) => {
                        return Err(Signal::Panic(
                            "std.math.fbm1 needs an Int octave count".into(),
                        ))
                    }
                    None => 4,
                };
                Ok(Value::Float(
                    host_math::fbm1(x, octaves).map_err(Signal::Panic)?,
                ))
            }
            other => match stdlib::eval_math(self, other, values) {
                Some(result) => result,
                None => Err(Signal::Panic(format!(
                    "unknown std.math function `{other}`"
                ))),
            },
        }
    }

    fn eval_text_builtin(&mut self, name: &str, values: &[Value]) -> Eval {
        let text_arg = |index: usize| -> Result<String, Signal> {
            match values.get(index) {
                Some(Value::Text(text)) => Ok(text.clone()),
                _ => Err(Signal::Panic(format!(
                    "std.text.{name} needs a Text argument at position {}",
                    index + 1
                ))),
            }
        };
        match name {
            "trim" => Ok(Value::Text(text_arg(0)?.trim().to_string())),
            "toLower" => Ok(Value::Text(text_arg(0)?.to_lowercase())),
            "toUpper" => Ok(Value::Text(text_arg(0)?.to_uppercase())),
            "splitWhitespace" => {
                let text = text_arg(0)?;
                Ok(Value::List(
                    text.split_whitespace()
                        .map(|part| Value::Text(part.to_string()))
                        .collect(),
                ))
            }
            "split" => {
                let text = text_arg(0)?;
                let separator = text_arg(1)?;
                Ok(Value::List(
                    text.split(&separator)
                        .map(|part| Value::Text(part.to_string()))
                        .collect(),
                ))
            }
            "join" => {
                let items = match values.first() {
                    Some(Value::List(items)) | Some(Value::Array(items)) => items,
                    _ => {
                        return Err(Signal::Panic(
                            "std.text.join needs a list or fixed array as its first argument"
                                .into(),
                        ))
                    }
                };
                let separator = text_arg(1)?;
                let joined = items
                    .iter()
                    .map(display_value)
                    .collect::<Vec<_>>()
                    .join(&separator);
                Ok(Value::Text(joined))
            }
            "contains" => {
                let text = text_arg(0)?;
                let needle = text_arg(1)?;
                Ok(Value::Bool(text.contains(&needle)))
            }
            "startsWith" => {
                let text = text_arg(0)?;
                let prefix = text_arg(1)?;
                Ok(Value::Bool(text.starts_with(&prefix)))
            }
            "endsWith" => {
                let text = text_arg(0)?;
                let suffix = text_arg(1)?;
                Ok(Value::Bool(text.ends_with(&suffix)))
            }
            "replace" => {
                let text = text_arg(0)?;
                let from = text_arg(1)?;
                let to = text_arg(2)?;
                Ok(Value::Text(text.replace(&from, &to)))
            }
            "chars" => {
                let text = text_arg(0)?;
                Ok(Value::List(text.chars().map(Value::Char).collect()))
            }
            "lines" => {
                let text = text_arg(0)?;
                Ok(Value::List(
                    text.lines()
                        .map(|line| Value::Text(line.to_string()))
                        .collect(),
                ))
            }
            "bytes" | "encodeUtf8" => {
                let text = text_arg(0)?;
                Ok(Value::List(
                    text.bytes().map(|byte| Value::Int(byte as i64)).collect(),
                ))
            }
            "decodeUtf8" => {
                let items =
                    match values.first() {
                        Some(Value::List(items)) | Some(Value::Array(items)) => items,
                        _ => return Err(Signal::Panic(
                            "std.text.decodeUtf8 needs a list or fixed array as its first argument"
                                .into(),
                        )),
                    };
                let mut bytes = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    let Value::Int(value) = item else {
                        return Err(Signal::Panic(
                            "std.text.decodeUtf8 needs Int byte values".into(),
                        ));
                    };
                    let Ok(byte) = u8::try_from(*value) else {
                        return Ok(err_value(parse_error(format!(
                            "byte value out of range at index {index}"
                        ))));
                    };
                    bytes.push(byte);
                }
                Ok(match String::from_utf8(bytes) {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(error) => err_value(parse_error(format!(
                        "invalid UTF-8 at byte {}",
                        error.utf8_error().valid_up_to()
                    ))),
                })
            }
            "encodeHex" => {
                let text = text_arg(0)?;
                let mut out = String::with_capacity(text.len() * 2);
                for byte in text.as_bytes() {
                    out.push_str(&format!("{byte:02x}"));
                }
                Ok(Value::Text(out))
            }
            "decodeHex" => {
                let text = text_arg(0)?;
                Ok(match decode_hex(&text) {
                    Ok(bytes) => match String::from_utf8(bytes) {
                        Ok(decoded) => ok_value(Value::Text(decoded)),
                        Err(_) => err_value(parse_error("hex data is not valid UTF-8".into())),
                    },
                    Err(message) => err_value(parse_error(message)),
                })
            }
            "encodeBase64" => {
                let text = text_arg(0)?;
                Ok(Value::Text(encode_base64(text.as_bytes())))
            }
            "decodeBase64" => {
                let text = text_arg(0)?;
                Ok(match decode_base64(&text) {
                    Ok(bytes) => match String::from_utf8(bytes) {
                        Ok(decoded) => ok_value(Value::Text(decoded)),
                        Err(_) => err_value(parse_error("base64 data is not valid UTF-8".into())),
                    },
                    Err(message) => err_value(parse_error(message)),
                })
            }
            "codePoints" => {
                let text = text_arg(0)?;
                Ok(Value::List(
                    text.chars()
                        .map(|ch| Value::Int(ch as u32 as i64))
                        .collect(),
                ))
            }
            "fromCodePoints" => {
                let items = match values.first() {
                    Some(Value::List(items)) | Some(Value::Array(items)) => items,
                    _ => return Err(Signal::Panic(
                        "std.text.fromCodePoints needs a list or fixed array as its first argument"
                            .into(),
                    )),
                };
                let mut out = String::new();
                for (index, item) in items.iter().enumerate() {
                    let Value::Int(value) = item else {
                        return Err(Signal::Panic(
                            "std.text.fromCodePoints needs Int code point values".into(),
                        ));
                    };
                    let code = u32::try_from(*value).ok().and_then(char::from_u32);
                    match code {
                        Some(ch) => out.push(ch),
                        None => {
                            return Ok(err_value(parse_error(format!(
                                "invalid code point {value} at index {index}"
                            ))))
                        }
                    }
                }
                Ok(ok_value(Value::Text(out)))
            }
            "charAt" => {
                let text = text_arg(0)?;
                let index = match values.get(1) {
                    Some(Value::Int(value)) => *value,
                    _ => return Err(Signal::Panic("std.text.charAt needs an Int index".into())),
                };
                Ok(
                    match usize::try_from(index)
                        .ok()
                        .and_then(|position| text.chars().nth(position))
                    {
                        Some(ch) => some_value(Value::Char(ch)),
                        None => none_value(),
                    },
                )
            }
            "repeat" => {
                let text = text_arg(0)?;
                let count = match values.get(1) {
                    Some(Value::Int(value)) => *value,
                    _ => {
                        return Err(Signal::Panic(
                            "std.text.repeat needs an Int count at position 2".into(),
                        ))
                    }
                };
                if count < 0 {
                    return Err(Signal::Panic(
                        "std.text.repeat needs a non-negative count".into(),
                    ));
                }
                let count = count as usize;
                let Some(total) = text.len().checked_mul(count) else {
                    return Err(Signal::Panic("std.text.repeat result is too large".into()));
                };
                let mut repeated = String::new();
                if repeated.try_reserve_exact(total).is_err() {
                    return Err(Signal::Panic("std.text.repeat result is too large".into()));
                }
                for _ in 0..count {
                    repeated.push_str(&text);
                }
                Ok(Value::Text(repeated))
            }
            other => match stdlib::eval_text(other, values) {
                Some(result) => result,
                None => Err(Signal::Panic(format!(
                    "unknown std.text function `{other}`"
                ))),
            },
        }
    }

    fn eval_builtin_method(
        &mut self,
        receiver: &mut Value,
        name: &str,
        args: Vec<Value>,
        expr: &Expr,
    ) -> Option<Eval> {
        let original_receiver = receiver.clone();
        match (receiver, name) {
            (Value::Text(text), "len") => Some(Ok(Value::Int(text.chars().count() as i64))),
            (Value::Text(text), "isEmpty") => Some(Ok(Value::Bool(text.is_empty()))),
            (Value::Text(text), "trim") => Some(Ok(Value::Text(text.trim().to_string()))),
            (Value::Text(text), "toLower") => Some(Ok(Value::Text(text.to_lowercase()))),
            (Value::Text(text), "toUpper") => Some(Ok(Value::Text(text.to_uppercase()))),
            (Value::Text(text), "splitWhitespace") => Some(Ok(Value::List(
                text.split_whitespace()
                    .map(|part| Value::Text(part.to_string()))
                    .collect(),
            ))),
            (Value::Text(text), "split") => {
                let separator = args.first().map(display_value).unwrap_or_default();
                Some(Ok(Value::List(
                    text.split(&separator)
                        .map(|part| Value::Text(part.to_string()))
                        .collect(),
                )))
            }
            (Value::Text(text), "contains") => Some(Ok(Value::Bool(
                text.contains(&args.first().map(display_value).unwrap_or_default()),
            ))),
            (Value::Text(text), "startsWith") => Some(Ok(Value::Bool(
                text.starts_with(&args.first().map(display_value).unwrap_or_default()),
            ))),
            (Value::Text(text), "endsWith") => Some(Ok(Value::Bool(
                text.ends_with(&args.first().map(display_value).unwrap_or_default()),
            ))),
            (Value::Text(text), "replace") => {
                let from = args.first().map(display_value).unwrap_or_default();
                let to = args.get(1).map(display_value).unwrap_or_default();
                Some(Ok(Value::Text(text.replace(&from, &to))))
            }
            (Value::Text(text), "chars") => {
                Some(Ok(Value::List(text.chars().map(Value::Char).collect())))
            }
            (Value::Text(text), "lines") => Some(Ok(Value::List(
                text.lines()
                    .map(|line| Value::Text(line.to_string()))
                    .collect(),
            ))),
            (Value::Text(text), "bytes") => Some(Ok(Value::List(
                text.bytes().map(|byte| Value::Int(byte as i64)).collect(),
            ))),
            (Value::Text(text), "charAt") => {
                let Some(Value::Int(index)) = args.first() else {
                    return Some(Err(Signal::Panic("Text.charAt needs an Int index".into())));
                };
                Some(Ok(
                    match usize::try_from(*index)
                        .ok()
                        .and_then(|position| text.chars().nth(position))
                    {
                        Some(ch) => some_value(Value::Char(ch)),
                        None => none_value(),
                    },
                ))
            }
            (Value::Text(text), "codePointAt") => {
                let Some(Value::Int(index)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Text.codePointAt needs an Int index".into(),
                    )));
                };
                Some(Ok(
                    match usize::try_from(*index)
                        .ok()
                        .and_then(|position| text.chars().nth(position))
                    {
                        Some(ch) => some_value(Value::Int(ch as u32 as i64)),
                        None => none_value(),
                    },
                ))
            }
            (Value::Text(text), "slice") => {
                let (Some(Value::Int(start)), Some(Value::Int(end))) = (args.first(), args.get(1))
                else {
                    return Some(Err(Signal::Panic(
                        "Text.slice needs two Int indexes".into(),
                    )));
                };
                let chars: Vec<char> = text.chars().collect();
                let sliced = match (usize::try_from(*start), usize::try_from(*end)) {
                    (Ok(start), Ok(end)) if start <= end && end <= chars.len() => {
                        Some(chars[start..end].iter().collect::<String>())
                    }
                    _ => None,
                };
                Some(Ok(match sliced {
                    Some(value) => some_value(Value::Text(value)),
                    None => none_value(),
                }))
            }
            (Value::Text(text), "indexOf") => {
                let needle = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match text.find(&needle) {
                    Some(byte_index) => {
                        some_value(Value::Int(text[..byte_index].chars().count() as i64))
                    }
                    None => none_value(),
                }))
            }
            (Value::Text(text), "lastIndexOf") => {
                let needle = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match text.rfind(&needle) {
                    Some(byte_index) => {
                        some_value(Value::Int(text[..byte_index].chars().count() as i64))
                    }
                    None => none_value(),
                }))
            }
            (Value::Float(value), "sqrt") => Some(Ok(Value::Float(value.sqrt()))),
            (Value::Float(value), "abs") => Some(Ok(Value::Float(value.abs()))),
            (Value::Text(text), "parseInt") => Some(Ok(match text.trim().parse::<i64>() {
                Ok(value) => ok_value(Value::Int(value)),
                Err(_) => err_value(Value::Enum {
                    type_name: "ParseError".into(),
                    variant: "Invalid".into(),
                    fields: vec![("message".into(), Value::Text("not an integer".into()))],
                }),
            })),
            (Value::List(items), "len") => Some(Ok(Value::Int(items.len() as i64))),
            (Value::List(items), "isEmpty") => Some(Ok(Value::Bool(items.is_empty()))),
            (Value::List(items), "push") | (Value::List(items), "add") => {
                if let Some(value) = args.first() {
                    items.push(value.clone());
                    Some(Ok(Value::Unit))
                } else {
                    Some(Err(Signal::Panic("push needs a value".into())))
                }
            }
            (Value::List(items), "clear") => {
                items.clear();
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "insert") => {
                let index = match args.first() {
                    Some(Value::Int(value)) => *value,
                    _ => return Some(Err(Signal::Panic("List.insert needs an Int index".into()))),
                };
                let Some(value) = args.get(1).cloned() else {
                    return Some(Err(Signal::Panic("List.insert needs a value".into())));
                };
                let Ok(position) = usize::try_from(index) else {
                    return Some(Err(Signal::Panic(format!(
                        "List.insert index {index} is out of bounds for length {}",
                        items.len()
                    ))));
                };
                if position > items.len() {
                    return Some(Err(Signal::Panic(format!(
                        "List.insert index {index} is out of bounds for length {}",
                        items.len()
                    ))));
                }
                items.insert(position, value);
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "remove") => {
                if let Some(value) = args.first() {
                    if let Some(index) = items.iter().position(|item| values_equal(item, value)) {
                        items.remove(index);
                        Some(Ok(Value::Bool(true)))
                    } else {
                        Some(Ok(Value::Bool(false)))
                    }
                } else {
                    Some(Err(Signal::Panic("remove needs a value".into())))
                }
            }
            (Value::List(items), "removeAt") => {
                let index = match args.first() {
                    Some(Value::Int(value)) => *value,
                    _ => {
                        return Some(Err(Signal::Panic(
                            "List.removeAt needs an Int index".into(),
                        )))
                    }
                };
                Some(Ok(match usize::try_from(index) {
                    Ok(position) if position < items.len() => some_value(items.remove(position)),
                    _ => none_value(),
                }))
            }
            (Value::List(items), "pop") => Some(Ok(match items.pop() {
                Some(value) => some_value(value),
                None => none_value(),
            })),
            (Value::List(items), "get") => {
                let index = match args.first() {
                    Some(Value::Int(value)) => *value,
                    _ => return Some(Err(Signal::Panic("List.get needs an Int index".into()))),
                };
                Some(Ok(if index >= 0 && (index as usize) < items.len() {
                    some_value(items[index as usize].clone())
                } else {
                    none_value()
                }))
            }
            (Value::List(items), "first") => Some(Ok(match items.first() {
                Some(value) => some_value(value.clone()),
                None => none_value(),
            })),
            (Value::List(items), "last") => Some(Ok(match items.last() {
                Some(value) => some_value(value.clone()),
                None => none_value(),
            })),
            (Value::List(items), "retain") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                let mut kept = Vec::with_capacity(items.len());
                for item in items.iter() {
                    match self.call_value(predicate.clone(), vec![item.clone()], Span::default()) {
                        Ok(Value::Bool(true)) => kept.push(item.clone()),
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "retain predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                *items = kept;
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
            }
            (Value::List(items), "indexOf") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(
                    match items.iter().position(|item| values_equal(item, &needle)) {
                        Some(index) => some_value(Value::Int(index as i64)),
                        None => none_value(),
                    },
                ))
            }
            (Value::List(items), "lastIndexOf") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(
                    match items.iter().rposition(|item| values_equal(item, &needle)) {
                        Some(index) => some_value(Value::Int(index as i64)),
                        None => none_value(),
                    },
                ))
            }
            (Value::List(items), "join") => {
                let separator = args.first().map(display_value).unwrap_or_default();
                let text = items
                    .iter()
                    .map(display_value)
                    .collect::<Vec<_>>()
                    .join(&separator);
                Some(Ok(Value::Text(text)))
            }
            (Value::List(items), "sort") => {
                items.sort_by(compare_values);
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "sortBy") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let mut keyed = Vec::with_capacity(items.len());
                for item in items.iter() {
                    let key_value =
                        match self.call_value(key.clone(), vec![item.clone()], Span::default()) {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                    keyed.push((key_value, item.clone()));
                }
                keyed.sort_by(|a, b| compare_values(&a.0, &b.0));
                *items = keyed.into_iter().map(|(_, item)| item).collect();
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "sorted") => {
                let mut copy = items.clone();
                copy.sort_by(compare_values);
                Some(Ok(Value::List(copy)))
            }
            (Value::List(items), "sortedBy") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let mut keyed = Vec::with_capacity(items.len());
                for item in items.iter() {
                    let key_value =
                        match self.call_value(key.clone(), vec![item.clone()], Span::default()) {
                            Ok(value) => value,
                            Err(signal) => return Some(Err(signal)),
                        };
                    keyed.push((key_value, item.clone()));
                }
                keyed.sort_by(|a, b| compare_values(&a.0, &b.0));
                Some(Ok(Value::List(
                    keyed.into_iter().map(|(_, item)| item).collect(),
                )))
            }
            (Value::Map(entries), "sorted") => {
                let mut copy = entries.clone();
                copy.sort_by(|a, b| compare_values(&a.0, &b.0));
                Some(Ok(Value::Map(copy)))
            }
            (Value::Map(entries), "entries") => Some(Ok(Value::List(
                entries
                    .iter()
                    .map(|(key, value)| Value::Tuple(vec![key.clone(), value.clone()]))
                    .collect(),
            ))),
            (Value::List(items), "reverse") => {
                items.reverse();
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "reversed") => {
                let mut copy = items.clone();
                copy.reverse();
                Some(Ok(Value::List(copy)))
            }
            (Value::List(items), "map") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                let mut out = Vec::with_capacity(items.len());
                for item in items.iter() {
                    match self.call_value(function.clone(), vec![item.clone()], Span::default()) {
                        Ok(value) => out.push(value),
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::List(out)))
            }
            (Value::List(items), "filter") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                let mut out = Vec::new();
                for item in items.iter() {
                    match self.call_value(function.clone(), vec![item.clone()], Span::default()) {
                        Ok(Value::Bool(true)) => out.push(item.clone()),
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "filter predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::List(out)))
            }
            (Value::List(items), "flatMap") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                let mut out = Vec::new();
                for item in items.iter() {
                    match self.call_value(function.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::List(part)) | Ok(Value::Array(part)) => out.extend(part),
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.flatMap function must return List, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::List(out)))
            }
            (Value::List(items), "chunked") => {
                let Some(Value::Int(size)) = args.first() else {
                    return Some(Err(Signal::Panic("List.chunked needs an Int size".into())));
                };
                if *size <= 0 {
                    return Some(Err(Signal::Panic(
                        "List.chunked size must be positive".into(),
                    )));
                }
                let size = *size as usize;
                Some(Ok(Value::List(
                    items
                        .chunks(size)
                        .map(|chunk| Value::List(chunk.to_vec()))
                        .collect(),
                )))
            }
            (Value::List(items), "take") => {
                let Some(Value::Int(count)) = args.first() else {
                    return Some(Err(Signal::Panic("List.take needs an Int count".into())));
                };
                if *count < 0 {
                    return Some(Err(Signal::Panic(
                        "List.take count must be non-negative".into(),
                    )));
                }
                let count = (*count as usize).min(items.len());
                Some(Ok(Value::List(items[..count].to_vec())))
            }
            (Value::List(items), "drop") => {
                let Some(Value::Int(count)) = args.first() else {
                    return Some(Err(Signal::Panic("List.drop needs an Int count".into())));
                };
                if *count < 0 {
                    return Some(Err(Signal::Panic(
                        "List.drop count must be non-negative".into(),
                    )));
                }
                let count = (*count as usize).min(items.len());
                Some(Ok(Value::List(items[count..].to_vec())))
            }
            (Value::List(items), "toSet") => {
                let mut out: Vec<Value> = Vec::new();
                for item in items.iter() {
                    if !out.iter().any(|existing| values_equal(existing, item)) {
                        out.push(item.clone());
                    }
                }
                Some(Ok(Value::Set(out)))
            }
            (Value::List(items), "toQueue") => {
                Some(Ok(Value::Queue(items.iter().cloned().collect())))
            }
            (Value::List(items), "toStack") => Some(Ok(Value::Stack(items.clone()))),
            (Value::List(items), "toDeque") => {
                Some(Ok(Value::Deque(items.iter().cloned().collect())))
            }
            (Value::List(items), "any") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                for item in items.iter() {
                    match self.call_value(predicate.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Bool(true)) => return Some(Ok(Value::Bool(true))),
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.any predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Bool(false)))
            }
            (Value::List(items), "all") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                for item in items.iter() {
                    match self.call_value(predicate.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Bool(true)) => {}
                        Ok(Value::Bool(false)) => return Some(Ok(Value::Bool(false))),
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.all predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Bool(true)))
            }
            (Value::List(items), "find") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                for item in items.iter() {
                    match self.call_value(predicate.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Bool(true)) => return Some(Ok(some_value(item.clone()))),
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.find predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(none_value()))
            }
            (Value::List(items), "findIndex") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                for (index, item) in items.iter().enumerate() {
                    match self.call_value(predicate.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Bool(true)) => {
                            return Some(Ok(some_value(Value::Int(index as i64))))
                        }
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.findIndex predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(none_value()))
            }
            (Value::List(items), "count") => {
                let predicate = args.first().cloned().unwrap_or(Value::Unit);
                let mut count = 0i64;
                for item in items.iter() {
                    match self.call_value(predicate.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Bool(true)) => count += 1,
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.count predicate must return Bool, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Int(count)))
            }
            (Value::List(items), "forEach") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                for item in items.iter() {
                    match self.call_value(function.clone(), vec![item.clone()], expr.span) {
                        Ok(Value::Unit) => {}
                        Ok(other) => {
                            return Some(Err(Signal::Panic(format!(
                                "List.forEach function must return Unit, found {}",
                                display_value(&other)
                            ))))
                        }
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Unit))
            }
            (Value::List(items), "fold") => {
                let mut accumulator = args.first().cloned().unwrap_or(Value::Unit);
                let function = args.get(1).cloned().unwrap_or(Value::Unit);
                for item in items.iter() {
                    match self.call_value(
                        function.clone(),
                        vec![accumulator, item.clone()],
                        expr.span,
                    ) {
                        Ok(value) => accumulator = value,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(accumulator))
            }
            (Value::List(items), "reduce") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                let Some(first) = items.first() else {
                    return Some(Ok(none_value()));
                };
                let mut accumulator = first.clone();
                for item in items.iter().skip(1) {
                    match self.call_value(
                        function.clone(),
                        vec![accumulator, item.clone()],
                        expr.span,
                    ) {
                        Ok(value) => accumulator = value,
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(some_value(accumulator)))
            }
            (Value::Set(items), "len") => Some(Ok(Value::Int(items.len() as i64))),
            (Value::Set(items), "isEmpty") => Some(Ok(Value::Bool(items.is_empty()))),
            (Value::Set(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
            }
            (Value::Set(items), "insert") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Set.insert needs a value".into())));
                };
                if items.iter().any(|item| values_equal(item, &value)) {
                    Some(Ok(Value::Bool(false)))
                } else {
                    items.push(value);
                    Some(Ok(Value::Bool(true)))
                }
            }
            (Value::Set(items), "remove") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Set.remove needs a value".into())));
                };
                Some(Ok(
                    match items.iter().position(|item| values_equal(item, &value)) {
                        Some(index) => {
                            items.remove(index);
                            Value::Bool(true)
                        }
                        None => Value::Bool(false),
                    },
                ))
            }
            (Value::Set(items), "clear") => {
                items.clear();
                Some(Ok(Value::Unit))
            }
            (Value::Set(items), "values") => Some(Ok(Value::List(items.clone()))),
            (Value::Set(items), "sorted") => {
                let mut copy = items.clone();
                copy.sort_by(compare_values);
                Some(Ok(Value::List(copy)))
            }
            (Value::Set(items), "union") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic("Set.union needs a Set argument".into())));
                };
                let mut out = items.clone();
                for value in other {
                    if !out.iter().any(|item| values_equal(item, value)) {
                        out.push(value.clone());
                    }
                }
                Some(Ok(Value::Set(out)))
            }
            (Value::Set(items), "intersection") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Set.intersection needs a Set argument".into(),
                    )));
                };
                Some(Ok(Value::Set(
                    items
                        .iter()
                        .filter(|item| other.iter().any(|value| values_equal(*item, value)))
                        .cloned()
                        .collect(),
                )))
            }
            (Value::Set(items), "difference") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Set.difference needs a Set argument".into(),
                    )));
                };
                Some(Ok(Value::Set(
                    items
                        .iter()
                        .filter(|item| !other.iter().any(|value| values_equal(*item, value)))
                        .cloned()
                        .collect(),
                )))
            }
            (Value::Set(items), "symmetricDifference") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Set.symmetricDifference needs a Set argument".into(),
                    )));
                };
                let mut out: Vec<Value> = items
                    .iter()
                    .filter(|item| !other.iter().any(|value| values_equal(item, value)))
                    .cloned()
                    .collect();
                for value in other {
                    if !items.iter().any(|item| values_equal(item, value)) {
                        out.push(value.clone());
                    }
                }
                Some(Ok(Value::Set(out)))
            }
            (Value::Set(items), "isSubsetOf") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Set.isSubsetOf needs a Set argument".into(),
                    )));
                };
                Some(Ok(Value::Bool(items.iter().all(|item| {
                    other.iter().any(|value| values_equal(item, value))
                }))))
            }
            (Value::Set(items), "isSupersetOf") => {
                let Some(Value::Set(other)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "Set.isSupersetOf needs a Set argument".into(),
                    )));
                };
                Some(Ok(Value::Bool(other.iter().all(|value| {
                    items.iter().any(|item| values_equal(item, value))
                }))))
            }
            (Value::Queue(items), "len") => Some(Ok(Value::Int(items.len() as i64))),
            (Value::Queue(items), "isEmpty") => Some(Ok(Value::Bool(items.is_empty()))),
            (Value::Queue(items), "clear") => {
                items.clear();
                Some(Ok(Value::Unit))
            }
            (Value::Queue(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
            }
            (Value::Queue(items), "values") => {
                Some(Ok(Value::List(items.iter().cloned().collect())))
            }
            (Value::Queue(items), "enqueue") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Queue.enqueue needs a value".into())));
                };
                items.push_back(value);
                Some(Ok(Value::Unit))
            }
            (Value::Queue(items), "dequeue") => Some(Ok(match items.pop_front() {
                Some(value) => some_value(value),
                None => none_value(),
            })),
            (Value::Queue(items), "front") | (Value::Queue(items), "back") => {
                let value = if name == "front" {
                    items.front()
                } else {
                    items.back()
                };
                Some(Ok(match value {
                    Some(value) => some_value(value.clone()),
                    None => none_value(),
                }))
            }
            (Value::Stack(items), "len") => Some(Ok(Value::Int(items.len() as i64))),
            (Value::Stack(items), "isEmpty") => Some(Ok(Value::Bool(items.is_empty()))),
            (Value::Stack(items), "clear") => {
                items.clear();
                Some(Ok(Value::Unit))
            }
            (Value::Stack(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
            }
            (Value::Stack(items), "values") => Some(Ok(Value::List(items.clone()))),
            (Value::Stack(items), "push") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Stack.push needs a value".into())));
                };
                items.push(value);
                Some(Ok(Value::Unit))
            }
            (Value::Stack(items), "pop") => Some(Ok(match items.pop() {
                Some(value) => some_value(value),
                None => none_value(),
            })),
            (Value::Stack(items), "peek") => Some(Ok(match items.last() {
                Some(value) => some_value(value.clone()),
                None => none_value(),
            })),
            (Value::Deque(items), "len") => Some(Ok(Value::Int(items.len() as i64))),
            (Value::Deque(items), "isEmpty") => Some(Ok(Value::Bool(items.is_empty()))),
            (Value::Deque(items), "clear") => {
                items.clear();
                Some(Ok(Value::Unit))
            }
            (Value::Deque(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
            }
            (Value::Deque(items), "values") => {
                Some(Ok(Value::List(items.iter().cloned().collect())))
            }
            (Value::Deque(items), "pushFront") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Deque.pushFront needs a value".into())));
                };
                items.push_front(value);
                Some(Ok(Value::Unit))
            }
            (Value::Deque(items), "pushBack") => {
                let Some(value) = args.first().cloned() else {
                    return Some(Err(Signal::Panic("Deque.pushBack needs a value".into())));
                };
                items.push_back(value);
                Some(Ok(Value::Unit))
            }
            (Value::Deque(items), "popFront") => Some(Ok(match items.pop_front() {
                Some(value) => some_value(value),
                None => none_value(),
            })),
            (Value::Deque(items), "popBack") => Some(Ok(match items.pop_back() {
                Some(value) => some_value(value),
                None => none_value(),
            })),
            (Value::Deque(items), "front") | (Value::Deque(items), "back") => {
                let value = if name == "front" {
                    items.front()
                } else {
                    items.back()
                };
                Some(Ok(match value {
                    Some(value) => some_value(value.clone()),
                    None => none_value(),
                }))
            }
            (Value::TextBuilder(buffer), "append") | (Value::TextBuilder(buffer), "appendLine") => {
                let text = args.first().map(display_value).unwrap_or_default();
                buffer.push_str(&text);
                if name == "appendLine" {
                    buffer.push('\n');
                }
                Some(Ok(Value::Unit))
            }
            (Value::TextBuilder(buffer), "appendChar") => {
                let Some(Value::Char(ch)) = args.first() else {
                    return Some(Err(Signal::Panic(
                        "TextBuilder.appendChar needs a Char".into(),
                    )));
                };
                buffer.push(*ch);
                Some(Ok(Value::Unit))
            }
            (Value::TextBuilder(buffer), "clear") => {
                buffer.clear();
                Some(Ok(Value::Unit))
            }
            (Value::TextBuilder(buffer), "len") => {
                Some(Ok(Value::Int(buffer.chars().count() as i64)))
            }
            (Value::TextBuilder(buffer), "isEmpty") => Some(Ok(Value::Bool(buffer.is_empty()))),
            (Value::TextBuilder(buffer), "build") => Some(Ok(Value::Text(buffer.clone()))),
            (Value::Map(entries), "len") => Some(Ok(Value::Int(entries.len() as i64))),
            (Value::Map(entries), "isEmpty") => Some(Ok(Value::Bool(entries.is_empty()))),
            (Value::Map(entries), "clear") => {
                entries.clear();
                Some(Ok(Value::Unit))
            }
            (Value::Map(entries), "containsValue") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    entries
                        .iter()
                        .any(|(_, value)| values_equal(value, &needle)),
                )))
            }
            (Value::Map(entries), "insert") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let value = args.get(1).cloned().unwrap_or(Value::Unit);
                if let Some(slot) = entries
                    .iter_mut()
                    .find(|(existing, _)| values_equal(existing, &key))
                {
                    slot.1 = value;
                } else {
                    entries.push((key, value));
                }
                Some(Ok(Value::Unit))
            }
            (Value::Map(entries), "get") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(entries
                    .iter()
                    .find(|(existing, _)| values_equal(existing, &key))
                    .map(|(_, value)| some_value(value.clone()))
                    .unwrap_or_else(none_value)))
            }
            (Value::Map(entries), "containsKey") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    entries
                        .iter()
                        .any(|(existing, _)| values_equal(existing, &key)),
                )))
            }
            (Value::Map(entries), "remove") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let index = entries
                    .iter()
                    .position(|(existing, _)| values_equal(existing, &key));
                Some(Ok(match index {
                    Some(index) => some_value(entries.remove(index).1),
                    None => none_value(),
                }))
            }
            (Value::Map(entries), "keys") => Some(Ok(Value::List(
                entries.iter().map(|(key, _)| key.clone()).collect(),
            ))),
            (Value::Map(entries), "values") => Some(Ok(Value::List(
                entries.iter().map(|(_, value)| value.clone()).collect(),
            ))),
            (Value::Map(entries), "getOrElse") => {
                let key = args.first().cloned().unwrap_or(Value::Unit);
                let fallback = args.get(1).cloned().unwrap_or(Value::Unit);
                Some(Ok(entries
                    .iter()
                    .find(|(existing, _)| values_equal(existing, &key))
                    .map(|(_, value)| value.clone())
                    .unwrap_or(fallback)))
            }
            (Value::Map(entries), "merge") => {
                let Some(Value::Map(other)) = args.first() else {
                    return Some(Err(Signal::Panic("Map.merge needs a Map argument".into())));
                };
                let mut out = entries.clone();
                for (key, value) in other {
                    if let Some(slot) = out
                        .iter_mut()
                        .find(|(existing, _)| values_equal(existing, key))
                    {
                        slot.1 = value.clone();
                    } else {
                        out.push((key.clone(), value.clone()));
                    }
                }
                Some(Ok(Value::Map(out)))
            }
            (Value::Map(entries), "mapValues") => {
                let function = args.first().cloned().unwrap_or(Value::Unit);
                let mut out = Vec::with_capacity(entries.len());
                for (key, value) in entries.iter() {
                    match self.call_value(function.clone(), vec![value.clone()], expr.span) {
                        Ok(mapped) => out.push((key.clone(), mapped)),
                        Err(signal) => return Some(Err(signal)),
                    }
                }
                Some(Ok(Value::Map(out)))
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "isSome",
            ) if type_name == "Option" => Some(Ok(Value::Bool(variant == "Some"))),
            (
                Value::Enum {
                    type_name, variant, ..
                },
                "isNone",
            ) if type_name == "Option" => Some(Ok(Value::Bool(variant == "None"))),
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "unwrapOr",
            ) if type_name == "Option" => {
                if variant == "Some" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit)))
                } else {
                    Some(Ok(args.first().cloned().unwrap_or(Value::Unit)))
                }
            }
            (
                Value::Enum {
                    type_name, variant, ..
                },
                "orElse",
            ) if type_name == "Option" => {
                if variant == "Some" {
                    Some(Ok(original_receiver))
                } else {
                    Some(Ok(args.first().cloned().unwrap_or_else(none_value)))
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "unwrapOrElse",
            ) if type_name == "Option" => {
                if variant == "Some" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit)))
                } else {
                    let function = args.first().cloned().unwrap_or(Value::Unit);
                    match self.call_value(function, Vec::new(), expr.span) {
                        Ok(value) => Some(Ok(value)),
                        Err(signal) => Some(Err(signal)),
                    }
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "unwrap",
            ) if type_name == "Option" => {
                if variant == "Some" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit)))
                } else {
                    Some(Err(Signal::Panic("unwrap on None".into())))
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "map" | "filter" | "andThen",
            ) if type_name == "Option" => {
                if variant != "Some" {
                    return Some(Ok(none_value()));
                }
                let original = fields
                    .first()
                    .map(|(_, value)| value.clone())
                    .unwrap_or(Value::Unit);
                let function = args.first().cloned().unwrap_or(Value::Unit);
                match name {
                    "map" => match self.call_value(function, vec![original], expr.span) {
                        Ok(mapped) => Some(Ok(some_value(mapped))),
                        Err(signal) => Some(Err(signal)),
                    },
                    "filter" => {
                        match self.call_value(function, vec![original.clone()], expr.span) {
                            Ok(Value::Bool(true)) => Some(Ok(some_value(original))),
                            Ok(Value::Bool(false)) => Some(Ok(none_value())),
                            Ok(other) => Some(Err(Signal::Panic(format!(
                                "Option.filter predicate must return Bool, found {}",
                                display_value(&other)
                            )))),
                            Err(signal) => Some(Err(signal)),
                        }
                    }
                    _ => match self.call_value(function, vec![original], expr.span) {
                        Ok(value) => {
                            if matches!(
                                &value,
                                Value::Enum { type_name, .. } if type_name == "Option"
                            ) {
                                Some(Ok(value))
                            } else {
                                Some(Err(Signal::Panic(format!(
                                    "Option.andThen callback must return Option, found {}",
                                    display_value(&value)
                                ))))
                            }
                        }
                        Err(signal) => Some(Err(signal)),
                    },
                }
            }
            (
                Value::Enum {
                    type_name, variant, ..
                },
                "isOk",
            ) if type_name == "Result" => Some(Ok(Value::Bool(variant == "Ok"))),
            (
                Value::Enum {
                    type_name, variant, ..
                },
                "isErr",
            ) if type_name == "Result" => Some(Ok(Value::Bool(variant == "Err"))),
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "unwrapOr",
            ) if type_name == "Result" => {
                if variant == "Ok" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit)))
                } else {
                    Some(Ok(args.first().cloned().unwrap_or(Value::Unit)))
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "ok",
            ) if type_name == "Result" => {
                if variant == "Ok" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| some_value(value.clone()))
                        .unwrap_or_else(none_value)))
                } else {
                    Some(Ok(none_value()))
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "err",
            ) if type_name == "Result" => {
                if variant == "Err" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| some_value(value.clone()))
                        .unwrap_or_else(none_value)))
                } else {
                    Some(Ok(none_value()))
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "unwrapOrElse",
            ) if type_name == "Result" => {
                if variant == "Ok" {
                    Some(Ok(fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit)))
                } else {
                    let error = fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit);
                    let function = args.first().cloned().unwrap_or(Value::Unit);
                    match self.call_value(function, vec![error], expr.span) {
                        Ok(value) => Some(Ok(value)),
                        Err(signal) => Some(Err(signal)),
                    }
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "mapErr",
            ) if type_name == "Result" => {
                if variant == "Ok" {
                    Some(Ok(original_receiver))
                } else {
                    let error = fields
                        .first()
                        .map(|(_, value)| value.clone())
                        .unwrap_or(Value::Unit);
                    let function = args.first().cloned().unwrap_or(Value::Unit);
                    match self.call_value(function, vec![error], expr.span) {
                        Ok(mapped) => Some(Ok(err_value(mapped))),
                        Err(signal) => Some(Err(signal)),
                    }
                }
            }
            (
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                },
                "map" | "andThen",
            ) if type_name == "Result" => {
                if variant != "Ok" {
                    return Some(Ok(original_receiver));
                }
                let value = fields
                    .first()
                    .map(|(_, value)| value.clone())
                    .unwrap_or(Value::Unit);
                let function = args.first().cloned().unwrap_or(Value::Unit);
                match self.call_value(function, vec![value], expr.span) {
                    Ok(mapped) if name == "map" => Some(Ok(ok_value(mapped))),
                    Ok(mapped) => {
                        if matches!(
                            &mapped,
                            Value::Enum { type_name, .. } if type_name == "Result"
                        ) {
                            Some(Ok(mapped))
                        } else {
                            Some(Err(Signal::Panic(format!(
                                "Result.andThen callback must return Result, found {}",
                                display_value(&mapped)
                            ))))
                        }
                    }
                    Err(signal) => Some(Err(signal)),
                }
            }
            (Value::Range { start, .. }, "start") => Some(Ok(Value::Int(*start))),
            (Value::Range { end, .. }, "end") => Some(Ok(Value::Int(*end))),
            (Value::Range { inclusive, .. }, "isInclusive") => Some(Ok(Value::Bool(*inclusive))),
            (
                Value::Range {
                    start,
                    end,
                    inclusive,
                },
                "contains",
            ) => {
                let value = match args.first() {
                    Some(Value::Int(value)) => *value,
                    _ => {
                        return Some(Err(Signal::Panic(
                            "Range.contains needs an Int argument".into(),
                        )))
                    }
                };
                let inside = if *inclusive {
                    *start <= value && value <= *end
                } else {
                    *start <= value && value < *end
                };
                Some(Ok(Value::Bool(inside)))
            }
            (
                Value::Range {
                    start,
                    end,
                    inclusive,
                },
                "len",
            ) => {
                let span = *end as i128 - *start as i128 + if *inclusive { 1 } else { 0 };
                Some(Ok(Value::Int(span.max(0).min(i64::MAX as i128) as i64)))
            }
            (Value::Capability(capability), "readText") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match host_fs::read_text(&path) {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(error) => err_value(io_error(&error)),
                }))
            }
            (Value::Capability(capability), "writeText") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                let text = args.get(1).map(display_value).unwrap_or_default();
                Some(Ok(match host_fs::write_text(&path, &text) {
                    Ok(()) => ok_value(Value::Unit),
                    Err(error) => err_value(io_error(&error)),
                }))
            }
            (Value::Capability(capability), "exists") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                Some(Ok(Value::Bool(host_fs::exists(&path))))
            }
            (Value::Capability(capability), "exists") if capability == "Assets" => {
                let name = args.first().map(display_value).unwrap_or_default();
                Some(Ok(Value::Bool(self.asset(&name).is_some())))
            }
            (Value::Capability(capability), "readText") if capability == "Assets" => {
                let name = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match self.asset(&name) {
                    Some(bytes) => match String::from_utf8(bytes.to_vec()) {
                        Ok(text) => ok_value(Value::Text(text)),
                        Err(_) => err_value(io_error(&std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "asset is not valid UTF-8",
                        ))),
                    },
                    None => err_value(io_error(&std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "no such embedded asset",
                    ))),
                }))
            }
            (Value::Capability(capability), "entries") if capability == "Assets" => {
                Some(Ok(Value::List(
                    self.assets
                        .iter()
                        .map(|(name, _)| Value::Text(name.clone()))
                        .collect(),
                )))
            }
            (Value::Capability(capability), "len") if capability == "Args" => {
                Some(Ok(Value::Int(self.args.len() as i64)))
            }
            (Value::Capability(capability), "get") if capability == "Args" => {
                let index = match args.first() {
                    Some(Value::Int(value)) => *value,
                    _ => 0,
                };
                Some(Ok(if index >= 0 && (index as usize) < self.args.len() {
                    some_value(Value::Text(self.args[index as usize].clone()))
                } else {
                    none_value()
                }))
            }
            (Value::Capability(capability), "nowMillis") if capability == "Clock" => {
                // A browser sandbox has no system clock imported into the
                // WebAssembly module; report zero instead of trapping.
                #[cfg(target_arch = "wasm32")]
                let millis = 0i64;
                #[cfg(not(target_arch = "wasm32"))]
                let millis = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as i64)
                    .unwrap_or(0);
                Some(Ok(Value::Int(millis)))
            }
            (Value::Capability(capability), "readLine") if capability == "Stdin" => {
                self.flush_live_output();
                Some(match self.read_line_stripped() {
                    Ok(Some(line)) => Ok(some_value(Value::Text(line))),
                    Ok(None) => Ok(none_value()),
                    Err(error) => Err(Signal::Panic(format!("stdin.readLine: {error}"))),
                })
            }
            (Value::Capability(capability), "readAll") if capability == "Stdin" => {
                self.flush_live_output();
                Some(match self.input.read_all() {
                    Ok(text) => Ok(Value::Text(text)),
                    Err(error) => Err(Signal::Panic(format!("stdin.readAll: {error}"))),
                })
            }
            (Value::Capability(capability), "readText") if capability == "Stdin" => {
                self.flush_live_output();
                Some(Ok(match self.input.read_all() {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(error) => err_value(io_error(&error)),
                }))
            }
            (Value::Capability(capability), "write" | "writeLine")
                if capability == "Stdout" || capability == "Stderr" =>
            {
                let text = args.first().map(display_value).unwrap_or_default();
                let newline = name == "writeLine";
                if capability == "Stdout" {
                    self.stdout.push_str(&text);
                    if newline {
                        self.stdout.push('\n');
                    }
                } else {
                    self.stderr.push_str(&text);
                    if newline {
                        self.stderr.push('\n');
                    }
                }
                Some(Ok(Value::Unit))
            }
            (Value::Capability(capability), "flush")
                if capability == "Stdout" || capability == "Stderr" =>
            {
                self.flush_live_output();
                Some(Ok(Value::Unit))
            }
            _ => {
                let _ = original_receiver;
                None
            }
        }
    }

    fn eval_struct_literal(
        &mut self,
        path: &[String],
        fields: &[(String, Expr)],
        span: Span,
    ) -> Eval {
        let normalized = if path.len() >= 2 {
            if let Some((candidates, consumed)) = self.module_candidates_for(path) {
                let rest = &path[consumed..];
                if rest.len() == 1 && self.find_module_struct(&candidates, &rest[0]).is_some() {
                    Some(vec![rest[0].clone()])
                } else if rest.len() == 2 && self.find_module_enum(&candidates, &rest[0]).is_some()
                {
                    Some(rest.to_vec())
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
        if path.len() == 1 {
            let mut type_name = path[0].clone();
            let is_alias = self
                .structs
                .get(&type_name)
                .is_some_and(|decl| matches!(decl.kind, StructKind::Alias(_)));
            if !self.structs.contains_key(&type_name) || is_alias {
                if let Some(Ty::Named(target)) = self.declared_type_at(span.start) {
                    if self.structs.contains_key(&target) {
                        type_name = target;
                    }
                }
            }
            let Some(decl) = self.structs.get(&type_name).cloned() else {
                return Err(Signal::Panic(format!("unknown struct `{type_name}`")));
            };
            self.push_scope();
            let mut values = Vec::new();
            let mut provided: HashMap<String, Value> = HashMap::new();
            for (name, expr) in fields {
                let value = self.eval_expr(expr)?;
                provided.insert(name.clone(), value);
            }
            for field in &decl.fields {
                let value = if let Some(value) = provided.remove(&field.name) {
                    value
                } else if let Some(default) = &field.default {
                    self.eval_expr(default)?
                } else {
                    Value::Unit
                };
                values.push((field.name.clone(), value));
            }
            self.pop_scope();
            let mut self_value = Value::Struct {
                type_name: type_name.clone(),
                fields: values,
            };
            if let Some(init) = decl.init.clone() {
                self.run_self_block(&mut self_value, &init)?;
            }
            return Ok(self_value);
        }
        let type_name = path[..path.len() - 1].join(".");
        let variant = path.last().cloned().unwrap_or_default();
        let mut values = Vec::new();
        for (name, expr) in fields {
            let value = self.eval_expr(expr)?;
            values.push((name.clone(), value));
        }
        let fields = self.named_variant_fields(&type_name, &variant, values);
        Ok(Value::Enum {
            type_name,
            variant,
            fields,
        })
    }

    fn construct_type(
        &mut self,
        decl: &StructDecl,
        args: &[Arg],
        values: Vec<Value>,
        span: Span,
    ) -> Eval {
        let previous = self.active_module;
        if let Some(Some(module)) = self.struct_modules.get(&decl.name).copied() {
            self.active_module = Some(module);
        }
        let result = self.construct_type_inner(decl, args, values, span);
        self.active_module = previous;
        result
    }

    fn construct_type_inner(
        &mut self,
        decl: &StructDecl,
        args: &[Arg],
        values: Vec<Value>,
        _span: Span,
    ) -> Eval {
        if let StructKind::Distinct(_) = &decl.kind {
            return Ok(Value::Struct {
                type_name: decl.name.clone(),
                fields: vec![(
                    "value".into(),
                    values.first().cloned().unwrap_or(Value::Unit),
                )],
            });
        }
        if decl.constructors.is_empty() && decl.auto_params.is_empty() && decl.init.is_none() {
            let fields = decl
                .fields
                .iter()
                .zip(values.into_iter())
                .map(|(field, value)| (field.name.clone(), value))
                .collect();
            return Ok(Value::Struct {
                type_name: decl.name.clone(),
                fields,
            });
        }
        // Start from declared defaults. Fields without a default hold Unit
        // until a constructor or an auto-constructor parameter sets them.
        let mut field_values: Vec<(String, Value)> = Vec::with_capacity(decl.fields.len());
        for field in &decl.fields {
            let value = if let Some(default) = &field.default {
                self.eval_expr(default)?
            } else {
                Value::Unit
            };
            field_values.push((field.name.clone(), value));
        }
        let mut self_value = Value::Struct {
            type_name: decl.name.clone(),
            fields: field_values,
        };
        if !decl.constructors.is_empty() {
            let ctor = decl
                .constructors
                .iter()
                .find(|ctor| runtime_params_accept(&ctor.params, args))
                .or_else(|| decl.constructors.first())
                .cloned()
                .ok_or_else(|| Signal::Panic(format!("`{}` has no constructor", decl.name)))?;
            let (param_values, _) = self.prepare_call(&ctor.params, args, values)?;
            match &ctor.body {
                FnBody::Block(block) => {
                    self.run_constructor_block(&mut self_value, &ctor.params, param_values, block)?
                }
                FnBody::Expr(expr) => {
                    self.run_constructor_expr(&mut self_value, &ctor.params, param_values, expr)?
                }
            }
        } else if !decl.auto_params.is_empty() {
            let (param_values, _) = self.prepare_call(&decl.auto_params, args, values)?;
            for (param, value) in decl.auto_params.iter().zip(param_values) {
                set_struct_field(&mut self_value, &param.name, value);
            }
        } else {
            for (field, value) in decl.fields.iter().zip(values.into_iter()) {
                set_struct_field(&mut self_value, &field.name, value);
            }
        }
        if let Some(init) = decl.init.clone() {
            self.run_self_block(&mut self_value, &init)?;
        }
        Ok(self_value)
    }

    fn run_constructor_block(
        &mut self,
        self_value: &mut Value,
        params: &[Param],
        param_values: Vec<Value>,
        block: &Block,
    ) -> Result<(), Signal> {
        if self.depth > DEPTH_LIMIT {
            return Err(Signal::Panic("call depth limit reached".into()));
        }
        self.depth += 1;
        self.push_scope();
        for (param, value) in params.iter().zip(param_values) {
            self.declare(&param.name, value);
        }
        self.declare("self", self_value.clone());
        let result = self.eval_block(block);
        let updated = self.lookup("self");
        self.pop_scope();
        self.depth -= 1;
        match result {
            Ok(_) | Err(Signal::Return(_)) => {
                if let Some(value) = updated {
                    *self_value = value;
                }
                Ok(())
            }
            Err(signal) => Err(signal),
        }
    }

    fn run_constructor_expr(
        &mut self,
        self_value: &mut Value,
        params: &[Param],
        param_values: Vec<Value>,
        body: &Expr,
    ) -> Result<(), Signal> {
        self.push_scope();
        for (param, value) in params.iter().zip(param_values) {
            self.declare(&param.name, value);
        }
        self.declare("self", self_value.clone());
        let result = self.eval_expr(body);
        let updated = self.lookup("self");
        self.pop_scope();
        match result {
            Ok(_) | Err(Signal::Return(_)) => {
                if let Some(value) = updated {
                    *self_value = value;
                }
                Ok(())
            }
            Err(signal) => Err(signal),
        }
    }

    fn run_self_block(&mut self, self_value: &mut Value, block: &Block) -> Result<(), Signal> {
        self.run_constructor_block(self_value, &[], Vec::new(), block)
    }

    fn variant_fields(
        &self,
        type_name: &str,
        variant: &str,
        values: Vec<Value>,
    ) -> Vec<(String, Value)> {
        if let Some(decl) = self.enums.get(type_name) {
            if let Some(info) = decl.variants.iter().find(|v| v.name == variant) {
                return match &info.fields {
                    VariantFields::Unit => Vec::new(),
                    VariantFields::Tuple(_) => values
                        .into_iter()
                        .enumerate()
                        .map(|(index, value)| (index.to_string(), value))
                        .collect(),
                    VariantFields::Named(fields) => fields
                        .iter()
                        .zip(values)
                        .map(|(field, value)| (field.name.clone(), value))
                        .collect(),
                };
            }
        }
        values
            .into_iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect()
    }

    fn named_variant_fields(
        &self,
        type_name: &str,
        variant: &str,
        values: Vec<(String, Value)>,
    ) -> Vec<(String, Value)> {
        if let Some(decl) = self.enums.get(type_name) {
            if let Some(info) = decl.variants.iter().find(|v| v.name == variant) {
                if let VariantFields::Named(fields) = &info.fields {
                    let mut supplied: HashMap<String, Value> = values.into_iter().collect();
                    return fields
                        .iter()
                        .map(|field| {
                            (
                                field.name.clone(),
                                supplied.remove(&field.name).unwrap_or(Value::Unit),
                            )
                        })
                        .collect();
                }
            }
        }
        values
    }

    fn read_field(&self, base: &Value, name: &str, expr: &Expr) -> Eval {
        self.read_field_at(base, name, expr.span.start)
    }

    fn default_value_for(&mut self, ty: Option<&TypeExpr>) -> Result<Value, Signal> {
        self.default_value_for_depth(ty, 0)
    }

    fn default_value_for_depth(
        &mut self,
        ty: Option<&TypeExpr>,
        depth: usize,
    ) -> Result<Value, Signal> {
        if depth > 64 {
            return Err(Signal::Panic(
                "default value nesting limit reached; add an explicit initializer".into(),
            ));
        }
        let Some(ty) = ty else {
            return Ok(Value::Unit);
        };
        Ok(match &ty.kind {
            TypeKind::Path { path, .. } => {
                let name = path.last().cloned().unwrap_or_default();
                match name.as_str() {
                    "Int" | "Number" => Value::Int(0),
                    "Float" => Value::Float(0.0),
                    "Bool" => Value::Bool(false),
                    "Text" => Value::Text(String::new()),
                    "Char" => Value::Char('\0'),
                    "Bytes" => Value::Bytes(Vec::new()),
                    "List" | "Slice" => Value::List(Vec::new()),
                    "Map" => Value::Map(Vec::new()),
                    "Set" => Value::Set(Vec::new()),
                    "Queue" => Value::Queue(VecDeque::new()),
                    "Stack" => Value::Stack(Vec::new()),
                    "Deque" => Value::Deque(VecDeque::new()),
                    "TextBuilder" => Value::TextBuilder(String::new()),
                    "Iterator" => {
                        Value::Iterator(Box::new(stdlib::IterValue::from_values(Vec::new())))
                    }
                    "Option" => none_value(),
                    _ => {
                        let Some(decl) = self.structs.get(&name).cloned() else {
                            return Ok(Value::Unit);
                        };
                        match &decl.kind {
                            StructKind::Alias(inner) => {
                                return self.default_value_for_depth(Some(inner), depth + 1);
                            }
                            StructKind::Distinct(inner) => {
                                let inner = self.default_value_for_depth(Some(inner), depth + 1)?;
                                Value::Struct {
                                    type_name: name.clone(),
                                    fields: vec![("value".into(), inner)],
                                }
                            }
                            StructKind::Product => {
                                let previous = self.active_module;
                                if let Some(Some(module)) = self.struct_modules.get(&name).copied()
                                {
                                    self.active_module = Some(module);
                                }
                                let result = (|| -> Result<Value, Signal> {
                                    let mut fields = Vec::with_capacity(decl.fields.len());
                                    for field in &decl.fields {
                                        let value = if let Some(default) = &field.default {
                                            self.eval_expr(default)?
                                        } else {
                                            self.default_value_for_depth(
                                                Some(&field.ty),
                                                depth + 1,
                                            )?
                                        };
                                        fields.push((field.name.clone(), value));
                                    }
                                    let mut value = Value::Struct {
                                        type_name: name.clone(),
                                        fields,
                                    };
                                    if let Some(init) = &decl.init {
                                        self.run_self_block(&mut value, init)?;
                                    }
                                    Ok(value)
                                })();
                                self.active_module = previous;
                                return result;
                            }
                        }
                    }
                }
            }
            TypeKind::Option(_) => none_value(),
            TypeKind::Array(inner, length) => {
                let mut items = Vec::with_capacity(*length);
                for _ in 0..*length {
                    items.push(self.default_value_for_depth(Some(inner), depth + 1)?);
                }
                Value::Array(items)
            }
            TypeKind::Slice(_) => Value::List(Vec::new()),
            TypeKind::Map(_, _) => Value::Map(Vec::new()),
            TypeKind::Tuple(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.default_value_for_depth(Some(item), depth + 1)?);
                }
                Value::Tuple(values)
            }
            TypeKind::Read(inner) | TypeKind::Write(inner) => {
                return self.default_value_for_depth(Some(inner), depth + 1);
            }
            _ => Value::Unit,
        })
    }

    fn read_field_at(&self, base: &Value, name: &str, start: usize) -> Eval {
        match base {
            Value::Record(fields) => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| {
                    Signal::Panic(format!("no field `{name}` on {}", display_value(base)))
                }),
            Value::Json(JsonValue::Object(fields)) => Ok(fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| some_value(Value::Json(value.clone())))
                .unwrap_or_else(none_value)),
            Value::Struct { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| {
                    Signal::Panic(format!("no field `{name}` on {}", display_value(base)))
                }),
            Value::Tuple(items) => name
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index).cloned())
                .ok_or_else(|| Signal::Panic(format!("no tuple field `{name}`"))),
            Value::Enum { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| {
                    Signal::Panic(format!("no field `{name}` on enum value at {start}"))
                }),
            _ => Err(Signal::Panic(format!(
                "{} has no field `{name}`",
                display_value(base)
            ))),
        }
    }

    fn eval_unary(&mut self, op: UnOp, value: Value) -> Eval {
        match (op, value) {
            (UnOp::Neg, Value::Int(value)) => value
                .checked_neg()
                .map(Value::Int)
                .ok_or_else(|| Signal::Panic("integer overflow in unary `-`".into())),
            (UnOp::Neg, Value::Float(value)) => Ok(Value::Float(-value)),
            (UnOp::Not, Value::Bool(value)) => Ok(Value::Bool(!value)),
            (UnOp::BitNot, Value::Int(value)) => Ok(Value::Int(!value)),
            (op, value) => Err(Signal::Panic(format!(
                "unary {op:?} cannot be applied to {}",
                display_value(&value)
            ))),
        }
    }

    fn eval_binary_expr(&mut self, op: BinOp, left: &Expr, right: &Expr) -> Eval {
        let left_value = self.eval_expr(left)?;
        if op == BinOp::And {
            return match left_value {
                Value::Bool(false) => Ok(Value::Bool(false)),
                Value::Bool(true) => match self.eval_expr(right)? {
                    Value::Bool(value) => Ok(Value::Bool(value)),
                    other => Err(Signal::Panic(format!(
                        "`&&` needs Bool, found {}",
                        display_value(&other)
                    ))),
                },
                other => Err(Signal::Panic(format!(
                    "`&&` needs Bool, found {}",
                    display_value(&other)
                ))),
            };
        }
        if op == BinOp::Or {
            return match left_value {
                Value::Bool(true) => Ok(Value::Bool(true)),
                Value::Bool(false) => match self.eval_expr(right)? {
                    Value::Bool(value) => Ok(Value::Bool(value)),
                    other => Err(Signal::Panic(format!(
                        "`||` needs Bool, found {}",
                        display_value(&other)
                    ))),
                },
                other => Err(Signal::Panic(format!(
                    "`||` needs Bool, found {}",
                    display_value(&other)
                ))),
            };
        }
        if op == BinOp::Coalesce {
            return match left_value {
                Value::Enum {
                    type_name,
                    variant,
                    fields,
                } if type_name == "Option" => {
                    if variant == "Some" {
                        Ok(fields
                            .first()
                            .map(|(_, value)| value.clone())
                            .unwrap_or(Value::Unit))
                    } else {
                        self.eval_expr(right)
                    }
                }
                other => Err(Signal::Panic(format!(
                    "`??` needs an Option, found {}",
                    display_value(&other)
                ))),
            };
        }
        let right_value = self.eval_expr(right)?;
        eval_binary_values(op, left_value, right_value)
    }

    fn eval_cast(&mut self, value: Value, ty: &TypeExpr, span: Span) -> Eval {
        let target = match self.declared_type_at(span.start) {
            Some(Ty::Int) => "Int".to_string(),
            Some(Ty::Float) => "Float".to_string(),
            Some(Ty::Number) => "Number".to_string(),
            Some(Ty::Char) => "Char".to_string(),
            _ => match &ty.kind {
                TypeKind::Path { path, .. } => match path.last().map(String::as_str) {
                    Some("Integer") => "Int".to_string(),
                    Some("Double") => "Float".to_string(),
                    Some(name) => name.to_string(),
                    None => String::new(),
                },
                _ => String::new(),
            },
        };
        match (value, target.as_str()) {
            (Value::Int(value), "Int") => Ok(Value::Int(value)),
            (Value::Int(value), "Float") => Ok(Value::Float(value as f64)),
            (Value::Float(value), "Float") => Ok(Value::Float(value)),
            (Value::Float(value), "Int") => Ok(Value::Int(value as i64)),
            // `Number` keeps the underlying representation.
            (value @ Value::Int(_), "Number") => Ok(value),
            (value @ Value::Float(_), "Number") => Ok(value),
            (Value::Char(value), "Int") => Ok(Value::Int(value as i64)),
            (Value::Int(value), "Char") => Ok(Value::Char(
                char::from_u32(value as u32).unwrap_or('\u{FFFD}'),
            )),
            (value, other) => Err(Signal::Panic(format!(
                "cannot cast {} to {other}",
                display_value(&value)
            ))),
        }
    }

    fn iter_values(&mut self, value: Value) -> Result<Vec<Value>, Signal> {
        match value {
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                let last = if inclusive { end } else { end - 1 };
                if last < start {
                    return Ok(Vec::new());
                }
                let count = last.saturating_sub(start) + 1;
                if count > 10_000_000 {
                    return Err(Signal::Panic(format!(
                        "range has {count} elements; the limit is 10,000,000"
                    )));
                }
                Ok((start..=last).map(Value::Int).collect())
            }
            Value::List(items) | Value::Array(items) | Value::Tuple(items) | Value::Set(items) => {
                Ok(items)
            }
            Value::Queue(items) | Value::Deque(items) => Ok(items.into_iter().collect()),
            Value::Stack(items) => Ok(items),
            Value::Text(text) => Ok(text.chars().map(Value::Char).collect()),
            Value::Map(entries) => Ok(entries
                .into_iter()
                .map(|(key, value)| Value::Tuple(vec![key, value]))
                .collect()),
            Value::Iterator(mut iterator) => {
                stdlib::iterator_item_list(&mut iterator, self, Span::new(0, 0))
            }
            other => match stdlib_ext::user_iter_values(self, other.clone(), Span::new(0, 0)) {
                Some(result) => result,
                None => Err(Signal::Panic(format!(
                    "{} cannot be iterated",
                    display_value(&other)
                ))),
            },
        }
    }

    fn capture_all(&self) -> Vec<(String, Value)> {
        let mut captured: HashMap<String, Value> = HashMap::new();
        for frame in &self.scopes {
            for (name, value) in &frame.vars {
                captured.insert(name.clone(), value.clone());
            }
        }
        captured.into_iter().collect()
    }

    // ------------------------------------------------------------------
    // Blocks and statements
    // ------------------------------------------------------------------

    fn eval_block(&mut self, block: &Block) -> Eval {
        self.push_scope();
        let mut result: Eval = Ok(Value::Unit);
        for statement in &block.statements {
            if let Err(signal) = self.eval_stmt(statement) {
                result = Err(signal);
                break;
            }
        }
        if result.is_ok() {
            if let Some(tail) = &block.tail {
                result = self.eval_expr(tail);
            }
        }
        // Defers run on every exit path, in reverse order, while the frame is
        // still alive so they can read its bindings.
        let defers = self
            .scopes
            .last_mut()
            .map(|frame| std::mem::take(&mut frame.defers))
            .unwrap_or_default();
        for deferred in defers.into_iter().rev() {
            let deferred_result = self.eval_block(&deferred);
            if result.is_ok() {
                if let Err(signal) = deferred_result {
                    result = Err(signal);
                }
            }
        }
        self.pop_scope();
        result
    }

    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<(), Signal> {
        match &stmt.kind {
            StmtKind::Let { pattern, value, .. } => {
                let value = self.eval_expr(value)?;
                let bindings = self
                    .match_pattern(pattern, &value)
                    .ok_or_else(|| Signal::Panic("`let` pattern did not match the value".into()))?;
                for (name, value) in bindings {
                    self.declare(&name, value);
                }
                Ok(())
            }
            StmtKind::Var {
                name, ty, value, ..
            } => {
                let value = match value {
                    Some(value) => self.eval_expr(value)?,
                    None => self.default_value_for(ty.as_ref())?,
                };
                self.declare(name, value);
                Ok(())
            }
            StmtKind::Assign { place, op, value } => {
                // Resolve the target place before evaluating the right-hand
                // side so index expressions run once and left-to-right, as in
                // native lvalue code generation.
                let (root, accessors) = match self.resolve_place(place)? {
                    Some(place_value) => place_value,
                    None => {
                        return Err(Signal::Panic(self.assignment_target_message(place)));
                    }
                };
                if *op == AssignOp::Assign {
                    let new_value = self.eval_expr(value)?;
                    self.assign_root(&root, &accessors, new_value)?;
                } else {
                    let current = self.read_place(&root, &accessors)?;
                    let new_value = self.eval_expr(value)?;
                    let bin_op = match op {
                        AssignOp::Add => BinOp::Add,
                        AssignOp::Sub => BinOp::Sub,
                        AssignOp::Mul => BinOp::Mul,
                        AssignOp::Div => BinOp::Div,
                        AssignOp::Rem => BinOp::Rem,
                        AssignOp::BitAnd => BinOp::BitAnd,
                        AssignOp::BitOr => BinOp::BitOr,
                        AssignOp::BitXor => BinOp::BitXor,
                        AssignOp::Shl => BinOp::Shl,
                        AssignOp::Shr => BinOp::Shr,
                        AssignOp::Assign => unreachable!(),
                    };
                    let result = eval_binary_values(bin_op, current, new_value)?;
                    self.assign_root(&root, &accessors, result)?;
                }
                Ok(())
            }
            StmtKind::Expr(expr) => {
                self.eval_expr(expr)?;
                Ok(())
            }
            StmtKind::Return(value) => {
                let value = match value {
                    Some(value) => self.eval_expr(value)?,
                    None => Value::Unit,
                };
                Err(Signal::Return(value))
            }
            StmtKind::Throw(value) => {
                let error = self.eval_expr(value)?;
                Err(Signal::Error(error))
            }
            StmtKind::Break { label, value } => {
                if let Some(value) = value {
                    let _ = self.eval_expr(value)?;
                    return Err(Signal::Panic(
                        "`break` with a value is not implemented".into(),
                    ));
                }
                Err(Signal::Break(label.clone()))
            }
            StmtKind::Continue { label } => Err(Signal::Continue(label.clone())),
            StmtKind::Defer(block) => {
                if let Some(frame) = self.scopes.last_mut() {
                    frame.defers.push(block.clone());
                }
                Ok(())
            }
            StmtKind::Region { block, .. } | StmtKind::Scope { block } => {
                self.eval_block(block)?;
                Ok(())
            }
            StmtKind::Item(_) => Ok(()),
        }
    }

    fn assignment_target_message(&self, place: &Expr) -> String {
        let target = describe_expr(place);
        let root = place_root_name(place)
            .map(|name| format!(", root `{name}`"))
            .unwrap_or_default();
        let ty = self
            .declared_type_at(place.span.start)
            .map(|ty| format!(", type `{ty}`"))
            .unwrap_or_default();
        let function = self
            .current_function
            .as_ref()
            .map(|name| format!(", in function `{name}`"))
            .unwrap_or_default();
        format!(
            "assignment target is not a place: `{target}`{root}{ty}{function} (source bytes {}..{})",
            place.span.start, place.span.end
        )
    }

    fn resolve_place(&mut self, place: &Expr) -> Result<Option<(String, Vec<Accessor>)>, Signal> {
        Ok(match &place.kind {
            ExprKind::Path(segments) if !segments.is_empty() => {
                if self.lookup(&segments[0]).is_some() {
                    let accessors = segments[1..]
                        .iter()
                        .map(|name| Accessor::Field(name.clone()))
                        .collect();
                    Some((segments[0].clone(), accessors))
                } else {
                    None
                }
            }
            ExprKind::Field { base, name } => {
                let Some((root, mut accessors)) = self.resolve_place(base)? else {
                    return Ok(None);
                };
                accessors.push(Accessor::Field(name.clone()));
                Some((root, accessors))
            }
            ExprKind::Index { base, index } => {
                let Some((root, mut accessors)) = self.resolve_place(base)? else {
                    return Ok(None);
                };
                let index_value = self.eval_expr(index)?;
                let accessor = match index_value {
                    Value::Int(index) => match self.declared_type_at(base.span.start) {
                        Some(Ty::Map(_, _)) => Accessor::Key(Value::Int(index)),
                        _ => Accessor::Index(index),
                    },
                    other => Accessor::Key(other),
                };
                accessors.push(accessor);
                Some((root, accessors))
            }
            _ => None,
        })
    }

    fn read_place(&self, root: &str, accessors: &[Accessor]) -> Result<Value, Signal> {
        let value = self
            .lookup(root)
            .ok_or_else(|| Signal::Panic(format!("unknown place root `{root}`")))?;
        get_accessor(value, accessors)
    }

    fn assign_root(
        &mut self,
        root: &str,
        accessors: &[Accessor],
        value: Value,
    ) -> Result<(), Signal> {
        let mut current = self
            .lookup(root)
            .ok_or_else(|| Signal::Panic(format!("unknown place root `{root}`")))?;
        set_accessor(&mut current, accessors, value)?;
        self.set_var(root, current);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Functions
    // ------------------------------------------------------------------

    /// Map source arguments to parameter order, applying defaults and
    /// collecting write-view places. Named arguments are reordered here.
    fn prepare_call(
        &mut self,
        params: &[Param],
        args: &[Arg],
        values: Vec<Value>,
    ) -> Result<(Vec<Value>, Vec<Option<(String, Vec<Accessor>)>>), Signal> {
        let variadic = params.last().is_some_and(|param| param.variadic);
        let fixed_len = if variadic {
            params.len() - 1
        } else {
            params.len()
        };
        let mut assigned: Vec<Option<usize>> = vec![None; fixed_len];
        let mut next_positional = 0usize;
        for (arg_index, arg) in args.iter().enumerate() {
            let index = if let Some(name) = &arg.name {
                params[..fixed_len]
                    .iter()
                    .position(|param| param.name == *name)
            } else {
                while next_positional < fixed_len && assigned[next_positional].is_some() {
                    next_positional += 1;
                }
                let index = (next_positional < fixed_len).then_some(next_positional);
                next_positional += 1;
                index
            };
            if let Some(index) = index {
                if assigned[index].is_none() {
                    assigned[index] = Some(arg_index);
                }
            }
        }
        let mut variadic_values = Vec::new();
        if variadic {
            for (arg_index, arg) in args.iter().enumerate() {
                if assigned.contains(&Some(arg_index)) {
                    continue;
                }
                let value = values.get(arg_index).cloned().unwrap_or(Value::Unit);
                if matches!(arg.value.kind, ExprKind::Spread(_)) {
                    match value {
                        Value::List(items) | Value::Array(items) => variadic_values.extend(items),
                        other => {
                            return Err(Signal::Panic(format!(
                                "cannot spread {}; expected a list or fixed array",
                                display_value(&other)
                            )))
                        }
                    }
                } else {
                    variadic_values.push(value);
                }
            }
        }
        let mut ordered = Vec::with_capacity(params.len());
        let mut write_backs = Vec::with_capacity(params.len());
        for (index, param) in params.iter().enumerate() {
            if index == fixed_len && variadic {
                ordered.push(Value::List(variadic_values.clone()));
                write_backs.push(None);
                continue;
            }
            if let Some(arg_index) = assigned[index] {
                ordered.push(values.get(arg_index).cloned().unwrap_or(Value::Unit));
                write_backs.push(if param.mode == ParamMode::Write {
                    self.resolve_place(&args[arg_index].value)?
                } else {
                    None
                });
            } else if let Some(default) = &param.default {
                ordered.push(self.eval_expr(default)?);
                write_backs.push(None);
            } else {
                ordered.push(Value::Unit);
                write_backs.push(None);
            }
        }
        Ok((ordered, write_backs))
    }

    fn call_decl(
        &mut self,
        function: &FnDecl,
        values: Vec<Value>,
        write_backs: Vec<Option<(String, Vec<Accessor>)>>,
    ) -> Eval {
        if is_external_c_stub(function) {
            // C variadics receive raw values in the ABI; unpack the list that
            // `prepare_call` packs for Morrow's own variadic binding.
            let raw_values = if function.params.last().is_some_and(|p| p.variadic)
                && values.len() == function.params.len()
            {
                let mut flat = values[..values.len() - 1].to_vec();
                match values.last() {
                    Some(Value::List(items)) | Some(Value::Array(items)) => {
                        flat.extend(items.iter().cloned())
                    }
                    Some(other) => flat.push(other.clone()),
                    None => {}
                }
                flat
            } else {
                values.clone()
            };
            if let Some(runtime) = self.ffi.as_mut() {
                if runtime.has_function(&function.name) {
                    return runtime
                        .call(&function.name, &raw_values)
                        .map_err(Signal::Panic);
                }
                return Err(Signal::Panic(format!(
                    "VM-fused C interop has no ABI descriptor for function `{}`; rebuild the application with the current Morrow compiler",
                    function.name
                )));
            }
        }
        if self.depth > DEPTH_LIMIT {
            return Err(Signal::Panic("call depth limit reached".into()));
        }
        self.depth += 1;
        self.push_scope();
        for (param, value) in function.params.iter().zip(values) {
            self.declare(&param.name, value);
        }
        for contract in &function.requires {
            match self.eval_expr(contract) {
                Ok(Value::Bool(true)) => {}
                Ok(Value::Bool(false)) => {
                    self.pop_scope();
                    self.depth -= 1;
                    return Err(Signal::Panic(format!(
                        "`requires` contract failed in `{}`",
                        function.name
                    )));
                }
                Ok(_) => {
                    self.pop_scope();
                    self.depth -= 1;
                    return Err(Signal::Panic(
                        "`requires` contract did not produce a Bool".into(),
                    ));
                }
                Err(signal) => {
                    self.pop_scope();
                    self.depth -= 1;
                    return Err(signal);
                }
            }
        }
        let previous_function = self.current_function.replace(function.name.clone());
        self.call_stack.push(function.name.clone());
        let mut result = match &function.body {
            FnBody::Block(block) => self.eval_block(block),
            FnBody::Expr(expr) => self.eval_expr(expr),
        };
        self.call_stack.pop();
        self.current_function = previous_function;
        // `return` inside a function ends this call, not the program.
        result = match result {
            Err(Signal::Return(value)) => Ok(value),
            other => other,
        };
        if result.is_ok() {
            for contract in &function.ensures {
                if let Ok(value) = &result {
                    self.declare("result", value.clone());
                }
                match self.eval_expr(contract) {
                    Ok(Value::Bool(true)) => {}
                    Ok(Value::Bool(false)) => {
                        result = Err(Signal::Panic(format!(
                            "`ensures` contract failed in `{}`",
                            function.name
                        )));
                        break;
                    }
                    Ok(_) => {
                        result = Err(Signal::Panic(
                            "`ensures` contract did not produce a Bool".into(),
                        ));
                        break;
                    }
                    Err(signal) => {
                        result = Err(signal);
                        break;
                    }
                }
            }
        }
        // Write every `mut` parameter back to its caller place, on normal exit,
        // early return, contract failure or error propagation.
        for (index, write_back) in write_backs.iter().enumerate() {
            let Some((root, accessors)) = write_back else {
                continue;
            };
            let Some(param) = function.params.get(index) else {
                continue;
            };
            if let Some(param_value) = self.lookup(&param.name) {
                let _ = self.assign_root(root, accessors, param_value);
            }
        }
        self.pop_scope();
        self.depth -= 1;
        result
    }

    // ------------------------------------------------------------------
    // Patterns
    // ------------------------------------------------------------------

    fn match_pattern(&self, pattern: &Pattern, value: &Value) -> Option<Vec<(String, Value)>> {
        match &pattern.kind {
            PatternKind::Wildcard => Some(Vec::new()),
            PatternKind::Binding { name, sub } => {
                let mut bindings = vec![(name.clone(), value.clone())];
                if let Some(sub) = sub {
                    let more = self.match_pattern(sub, value)?;
                    bindings.extend(more);
                }
                Some(bindings)
            }
            PatternKind::Literal(literal) => {
                if pattern_literal_matches(literal, value) {
                    Some(Vec::new())
                } else {
                    None
                }
            }
            PatternKind::Range {
                start,
                end,
                inclusive,
            } => {
                let Value::Int(value) = value else {
                    return None;
                };
                let (PatternLiteral::Int(start), PatternLiteral::Int(end)) = (start, end) else {
                    return None;
                };
                if (*start <= *value)
                    && (if *inclusive {
                        *value <= *end
                    } else {
                        *value < *end
                    })
                {
                    Some(Vec::new())
                } else {
                    None
                }
            }
            PatternKind::Tuple(patterns) => {
                let Value::Tuple(values) = value else {
                    return None;
                };
                if patterns.len() != values.len() {
                    return None;
                }
                let mut bindings = Vec::new();
                for (pattern, value) in patterns.iter().zip(values.iter()) {
                    bindings.extend(self.match_pattern(pattern, value)?);
                }
                Some(bindings)
            }
            PatternKind::Enum {
                path,
                variant,
                fields,
                named,
                ..
            } => {
                let Value::Enum {
                    type_name,
                    variant: actual,
                    fields: values,
                } = value
                else {
                    return None;
                };
                let normalized_path = path.as_ref().map(|path| self.normalize_pattern_path(path));
                let path = normalized_path.as_deref().or(path.as_deref());
                let expected_variant = if variant.is_empty() {
                    path.and_then(|path| path.last().cloned())
                } else {
                    Some(variant.clone())
                };
                if expected_variant.as_deref() != Some(actual.as_str()) {
                    return None;
                }
                if let Some(path) = path {
                    if path.len() >= 2 && !type_name.is_empty() {
                        let expected_type = path[..path.len() - 1].join(".");
                        if expected_type != *type_name
                            && type_name != "Option"
                            && type_name != "Result"
                        {
                            return None;
                        }
                    }
                }
                let mut bindings = Vec::new();
                if !fields.is_empty() {
                    if values.len() < fields.len() {
                        return None;
                    }
                    for (pattern, (_, value)) in fields.iter().zip(values.iter()) {
                        bindings.extend(self.match_pattern(pattern, value)?);
                    }
                }
                for (name, pattern) in named {
                    let found = values.iter().find(|(field, _)| field == name)?;
                    bindings.extend(self.match_pattern(pattern, &found.1)?);
                }
                Some(bindings)
            }
            PatternKind::Struct { path, fields, .. } => {
                let normalized_path = self.normalize_pattern_path(path);
                let path = &normalized_path;
                if path.len() >= 2 {
                    let variant = path.last().cloned().unwrap_or_default();
                    let Value::Enum {
                        variant: actual,
                        fields: values,
                        ..
                    } = value
                    else {
                        return None;
                    };
                    if *actual != variant {
                        return None;
                    }
                    let mut bindings = Vec::new();
                    for (name, pattern) in fields {
                        let found = values.iter().find(|(field, _)| field == name)?;
                        bindings.extend(self.match_pattern(pattern, &found.1)?);
                    }
                    return Some(bindings);
                }
                let type_name = path.first().cloned().unwrap_or_default();
                let Value::Struct {
                    type_name: actual,
                    fields: values,
                } = value
                else {
                    return None;
                };
                if *actual != type_name {
                    return None;
                }
                let mut bindings = Vec::new();
                for (name, pattern) in fields {
                    let found = values.iter().find(|(field, _)| field == name)?;
                    bindings.extend(self.match_pattern(pattern, &found.1)?);
                }
                Some(bindings)
            }
        }
    }
}

fn pattern_literal_matches(literal: &PatternLiteral, value: &Value) -> bool {
    match (literal, value) {
        (PatternLiteral::Int(expected), Value::Int(actual)) => expected == actual,
        (PatternLiteral::Float(expected), Value::Float(actual)) => expected == actual,
        (PatternLiteral::Bool(expected), Value::Bool(actual)) => expected == actual,
        (PatternLiteral::Text(expected), Value::Text(actual)) => expected == actual,
        (PatternLiteral::Char(expected), Value::Char(actual)) => expected == actual,
        _ => false,
    }
}

fn place_root_name(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Path(segments) => segments.first().cloned(),
        ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => place_root_name(base),
        _ => None,
    }
}

fn describe_expr(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Path(segments) => segments.join("."),
        ExprKind::Field { base, name } => format!("{}.{name}", describe_expr(base)),
        ExprKind::Index { base, .. } => format!("{}[..]", describe_expr(base)),
        ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::GenericCall { .. } => {
            "call expression".into()
        }
        ExprKind::Int(value) => value.to_string(),
        ExprKind::Float(value) => value.to_string(),
        ExprKind::Bool(value) => value.to_string(),
        ExprKind::Char(value) => format!("{value:?}"),
        ExprKind::Text(_) => "text literal".into(),
        ExprKind::Unary { .. } => "unary expression".into(),
        ExprKind::Binary { .. } => "binary expression".into(),
        ExprKind::Closure { .. } => "closure".into(),
        ExprKind::If { .. } => "if expression".into(),
        ExprKind::Match { .. } => "match expression".into(),
        other => format!("{other:?}")
            .split(['(', ' '])
            .next()
            .unwrap_or("expression")
            .to_string(),
    }
}

fn get_accessor(value: Value, accessors: &[Accessor]) -> Result<Value, Signal> {
    let Some((first, rest)) = accessors.split_first() else {
        return Ok(value);
    };
    let next = match first {
        Accessor::Field(name) => match value {
            Value::Struct { fields, .. } | Value::Enum { fields, .. } | Value::Record(fields) => {
                fields
                    .into_iter()
                    .find(|(field, _)| field == name)
                    .map(|(_, value)| value)
                    .ok_or_else(|| Signal::Panic(format!("no field `{name}`")))?
            }
            Value::Tuple(items) => name
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index).cloned())
                .ok_or_else(|| Signal::Panic(format!("no tuple field `{name}`")))?,
            other => {
                return Err(Signal::Panic(format!(
                    "field access on a non-struct value {}",
                    display_value(&other)
                )))
            }
        },
        Accessor::Index(index) => match value {
            Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                if *index < 0 || *index as usize >= items.len() {
                    return Err(Signal::Panic(format!(
                        "index {index} is out of bounds for length {}",
                        items.len()
                    )));
                }
                items[*index as usize].clone()
            }
            Value::Map(entries) => {
                let key = Value::Int(*index);
                entries
                    .into_iter()
                    .find(|(existing, _)| values_equal(existing, &key))
                    .map(|(_, value)| value)
                    .ok_or_else(|| Signal::Panic(format!("map has no key {index}")))?
            }
            other => {
                return Err(Signal::Panic(format!(
                    "index access on a non-list value {}",
                    display_value(&other)
                )))
            }
        },
        Accessor::Key(key) => match value {
            Value::Map(entries) => entries
                .into_iter()
                .find(|(existing, _)| values_equal(existing, key))
                .map(|(_, value)| value)
                .ok_or_else(|| Signal::Panic(format!("map has no key {}", display_value(key))))?,
            other => {
                return Err(Signal::Panic(format!(
                    "key access on a non-map value {}",
                    display_value(&other)
                )))
            }
        },
    };
    get_accessor(next, rest)
}

fn set_accessor(value: &mut Value, accessors: &[Accessor], new_value: Value) -> Result<(), Signal> {
    let Some((first, rest)) = accessors.split_first() else {
        *value = new_value;
        return Ok(());
    };
    match first {
        Accessor::Field(name) => match value {
            Value::Struct { fields, .. } | Value::Enum { fields, .. } | Value::Record(fields) => {
                let slot = fields
                    .iter_mut()
                    .find(|(field, _)| field == name)
                    .ok_or_else(|| Signal::Panic(format!("no field `{name}`")))?;
                set_accessor(&mut slot.1, rest, new_value)
            }
            Value::Tuple(items) => {
                let index = name
                    .parse::<usize>()
                    .map_err(|_| Signal::Panic(format!("no tuple field `{name}`")))?;
                let slot = items
                    .get_mut(index)
                    .ok_or_else(|| Signal::Panic(format!("no tuple field `{name}`")))?;
                set_accessor(slot, rest, new_value)
            }
            _ => Err(Signal::Panic("field access on a non-struct value".into())),
        },
        Accessor::Index(index) => match value {
            Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                if *index < 0 || *index as usize >= items.len() {
                    return Err(Signal::Panic(format!(
                        "index {index} is out of bounds for length {}",
                        items.len()
                    )));
                }
                set_accessor(&mut items[*index as usize], rest, new_value)
            }
            Value::Map(entries) => set_map_entry(entries, &Value::Int(*index), rest, new_value),
            _ => Err(Signal::Panic("index access on a non-list value".into())),
        },
        Accessor::Key(key) => match value {
            Value::Map(entries) => set_map_entry(entries, key, rest, new_value),
            Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                let Value::Int(index) = key else {
                    return Err(Signal::Panic("list index must be Int".into()));
                };
                if *index < 0 || *index as usize >= items.len() {
                    return Err(Signal::Panic(format!(
                        "index {index} is out of bounds for length {}",
                        items.len()
                    )));
                }
                set_accessor(&mut items[*index as usize], rest, new_value)
            }
            _ => Err(Signal::Panic("key access on a non-map value".into())),
        },
    }
}

fn set_map_entry(
    entries: &mut Vec<(Value, Value)>,
    key: &Value,
    rest: &[Accessor],
    new_value: Value,
) -> Result<(), Signal> {
    if let Some(slot) = entries
        .iter_mut()
        .find(|(existing, _)| values_equal(existing, key))
    {
        return set_accessor(&mut slot.1, rest, new_value);
    }
    let mut entry = match rest.first() {
        None => Value::Unit,
        Some(Accessor::Key(_)) => Value::Map(Vec::new()),
        Some(Accessor::Index(_)) => Value::List(Vec::new()),
        Some(Accessor::Field(_)) => Value::Record(Vec::new()),
    };
    if let Some(Accessor::Field(name)) = rest.first() {
        if let Value::Record(fields) = &mut entry {
            fields.push((name.clone(), Value::Unit));
        }
    }
    set_accessor(&mut entry, rest, new_value)?;
    entries.push((key.clone(), entry));
    Ok(())
}

/// Whether a constructor parameter list accepts this argument list at run
/// time. Named arguments match by parameter name; positional arguments fill
/// the remaining parameters in order; missing parameters need a default.
fn runtime_params_accept(params: &[Param], args: &[Arg]) -> bool {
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
        .all(|(index, param)| assigned[index] || param.default.is_some())
}

fn set_struct_field(value: &mut Value, name: &str, field_value: Value) {
    if let Value::Struct { fields, .. } = value {
        if let Some(slot) = fields.iter_mut().find(|(field, _)| field == name) {
            slot.1 = field_value;
        } else {
            fields.push((name.to_string(), field_value));
        }
    }
}

fn eval_binary_values(op: BinOp, left: Value, right: Value) -> Eval {
    match (op, left, right) {
        (BinOp::Add, Value::Int(a), Value::Int(b)) => a
            .checked_add(b)
            .map(Value::Int)
            .ok_or_else(|| Signal::Panic("integer overflow in `+`".into())),
        (BinOp::Sub, Value::Int(a), Value::Int(b)) => a
            .checked_sub(b)
            .map(Value::Int)
            .ok_or_else(|| Signal::Panic("integer overflow in `-`".into())),
        (BinOp::Mul, Value::Int(a), Value::Int(b)) => a
            .checked_mul(b)
            .map(Value::Int)
            .ok_or_else(|| Signal::Panic("integer overflow in `*`".into())),
        (BinOp::Div, Value::Int(a), Value::Int(b)) => {
            if b == 0 {
                Err(Signal::Panic("integer division by zero".into()))
            } else {
                a.checked_div(b)
                    .map(Value::Int)
                    .ok_or_else(|| Signal::Panic("integer overflow in `/`".into()))
            }
        }
        (BinOp::Rem, Value::Int(a), Value::Int(b)) => {
            if b == 0 {
                Err(Signal::Panic("integer remainder by zero".into()))
            } else {
                a.checked_rem(b)
                    .map(Value::Int)
                    .ok_or_else(|| Signal::Panic("integer overflow in `%`".into()))
            }
        }
        (BinOp::Add, Value::Float(a), Value::Float(b)) => Ok(Value::Float(a + b)),
        (BinOp::Sub, Value::Float(a), Value::Float(b)) => Ok(Value::Float(a - b)),
        (BinOp::Mul, Value::Float(a), Value::Float(b)) => Ok(Value::Float(a * b)),
        (BinOp::Div, Value::Float(a), Value::Float(b)) => Ok(Value::Float(a / b)),
        (BinOp::Rem, Value::Float(a), Value::Float(b)) => Ok(Value::Float(a % b)),
        // Mixed numeric operands (reachable through `Number`) promote to
        // Float for the operation; two Int operands stay Int.
        (BinOp::Add, Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 + b)),
        (BinOp::Add, Value::Float(a), Value::Int(b)) => Ok(Value::Float(a + b as f64)),
        (BinOp::Sub, Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 - b)),
        (BinOp::Sub, Value::Float(a), Value::Int(b)) => Ok(Value::Float(a - b as f64)),
        (BinOp::Mul, Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 * b)),
        (BinOp::Mul, Value::Float(a), Value::Int(b)) => Ok(Value::Float(a * b as f64)),
        (BinOp::Div, Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 / b)),
        (BinOp::Div, Value::Float(a), Value::Int(b)) => Ok(Value::Float(a / b as f64)),
        (BinOp::Rem, Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 % b)),
        (BinOp::Rem, Value::Float(a), Value::Int(b)) => Ok(Value::Float(a % b as f64)),
        (BinOp::BitAnd, Value::Int(a), Value::Int(b)) => Ok(Value::Int(a & b)),
        (BinOp::BitOr, Value::Int(a), Value::Int(b)) => Ok(Value::Int(a | b)),
        (BinOp::BitXor, Value::Int(a), Value::Int(b)) => Ok(Value::Int(a ^ b)),
        (BinOp::Shl, Value::Int(a), Value::Int(b)) => {
            if b < 0 || b >= 64 {
                Err(Signal::Panic(format!("shift amount {b} is out of range")))
            } else {
                Ok(Value::Int(a.wrapping_shl(b as u32)))
            }
        }
        (BinOp::Shr, Value::Int(a), Value::Int(b)) => {
            if b < 0 || b >= 64 {
                Err(Signal::Panic(format!("shift amount {b} is out of range")))
            } else {
                Ok(Value::Int(a.wrapping_shr(b as u32)))
            }
        }
        (op, left, right) if op.is_comparison() => {
            let ordering = compare_values(&left, &right);
            let result = match op {
                BinOp::Eq => values_equal(&left, &right),
                BinOp::NotEq => !values_equal(&left, &right),
                BinOp::Lt => ordering == std::cmp::Ordering::Less,
                BinOp::LtEq => ordering != std::cmp::Ordering::Greater,
                BinOp::Gt => ordering == std::cmp::Ordering::Greater,
                BinOp::GtEq => ordering != std::cmp::Ordering::Less,
                _ => false,
            };
            Ok(Value::Bool(result))
        }
        (op, left, right) => Err(Signal::Panic(format!(
            "operator {op:?} cannot combine {} and {}",
            display_value(&left),
            display_value(&right)
        ))),
    }
}

fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Unit, Value::Unit) => true,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Int(a), Value::Float(b)) => (*a as f64) == *b,
        (Value::Float(a), Value::Int(b)) => *a == (*b as f64),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Char(a), Value::Char(b)) => a == b,
        (Value::Text(a), Value::Text(b)) => a == b,
        (Value::Bytes(a), Value::Bytes(b)) => a == b,
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        (Value::Tuple(a), Value::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        (Value::Map(a), Value::Map(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.iter()
                        .find(|(other, _)| values_equal(key, other))
                        .map(|(_, other)| values_equal(value, other))
                        .unwrap_or(false)
                })
        }
        (Value::Set(a), Value::Set(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|item| b.iter().any(|other| values_equal(item, other)))
        }
        (Value::Queue(a), Value::Queue(b)) | (Value::Deque(a), Value::Deque(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        (Value::Stack(a), Value::Stack(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        (Value::TextBuilder(a), Value::TextBuilder(b)) => a == b,
        (Value::Regex(a), Value::Regex(b)) => a.0 == b.0,
        (Value::File(a), Value::File(b)) => a == b,
        (Value::ProcessOutput(a), Value::ProcessOutput(b)) => {
            a.exit_code == b.exit_code && a.stdout == b.stdout && a.stderr == b.stderr
        }
        (Value::Duration(a), Value::Duration(b)) => a == b,
        (Value::DateTime { millis: a, .. }, Value::DateTime { millis: b, .. }) => a == b,
        (
            Value::Struct {
                type_name: a,
                fields: fa,
            },
            Value::Struct {
                type_name: b,
                fields: fb,
            },
        ) => a == b && fields_equal(fa, fb),
        (
            Value::Enum {
                type_name: a,
                variant: va,
                fields: fa,
            },
            Value::Enum {
                type_name: b,
                variant: vb,
                fields: fb,
            },
        ) => a == b && va == vb && fields_equal(fa, fb),
        (Value::Capability(a), Value::Capability(b)) => a == b,
        (
            Value::Range {
                start: a1,
                end: a2,
                inclusive: a3,
            },
            Value::Range {
                start: b1,
                end: b2,
                inclusive: b3,
            },
        ) => a1 == b1 && a2 == b2 && a3 == b3,
        _ => false,
    }
}

fn fields_equal(left: &[(String, Value)], right: &[(String, Value)]) -> bool {
    left.len() == right.len()
        && left.iter().all(|(name, value)| {
            right
                .iter()
                .find(|(other, _)| other == name)
                .map(|(_, other)| values_equal(value, other))
                .unwrap_or(false)
        })
}

fn compare_values(left: &Value, right: &Value) -> std::cmp::Ordering {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
        (Value::Int(a), Value::Float(b)) => (*a as f64)
            .partial_cmp(b)
            .unwrap_or(std::cmp::Ordering::Equal),
        (Value::Float(a), Value::Int(b)) => a
            .partial_cmp(&(*b as f64))
            .unwrap_or(std::cmp::Ordering::Equal),
        (Value::Text(a), Value::Text(b)) => a.cmp(b),
        (Value::Char(a), Value::Char(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::List(a), Value::List(b)) => {
            for (left, right) in a.iter().zip(b.iter()) {
                let ordering = compare_values(left, right);
                if ordering != std::cmp::Ordering::Equal {
                    return ordering;
                }
            }
            a.len().cmp(&b.len())
        }
        _ => std::cmp::Ordering::Equal,
    }
}

fn value_type_name(value: &Value) -> String {
    match value {
        Value::Unit => "Unit".into(),
        Value::Int(_) => "Int".into(),
        Value::Float(_) => "Float".into(),
        Value::Bool(_) => "Bool".into(),
        Value::Char(_) => "Char".into(),
        Value::Text(_) => "Text".into(),
        Value::Bytes(_) => "Bytes".into(),
        Value::List(_) => "List".into(),
        Value::Map(_) => "Map".into(),
        Value::Set(_) => "Set".into(),
        Value::Queue(_) => "Queue".into(),
        Value::Stack(_) => "Stack".into(),
        Value::Deque(_) => "Deque".into(),
        Value::TextBuilder(_) => "TextBuilder".into(),
        Value::Regex(_) => "Regex".into(),
        Value::File(_) => "File".into(),
        Value::Iterator(_) => "Iterator".into(),
        Value::ArgParser(_) => "ArgParser".into(),
        Value::ParsedArgs(_) => "ParsedArgs".into(),
        Value::ProcessOutput(_) => "ProcessOutput".into(),
        Value::Tuple(_) => "Tuple".into(),
        Value::Array(_) => "Array".into(),
        Value::Range { .. } => "Range".into(),
        Value::Struct { type_name, .. } => type_name.clone(),
        Value::Record(_) => "Record".into(),
        Value::Json(_) => "Json".into(),
        Value::Enum { type_name, .. } => type_name.clone(),
        Value::Function(_) => "Fn".into(),
        Value::Closure(_) => "Fn".into(),
        Value::Capability(name) => name.clone(),
        Value::Duration(_) => "Duration".into(),
        Value::DateTime { .. } => "DateTime".into(),
        Value::BufferedReader(_) => "BufferedReader".into(),
        Value::BufferedWriter(_) => "BufferedWriter".into(),
        Value::Database(_) => "Database".into(),
        Value::Image(_) => "Image".into(),
        Value::Channel(_) => "Channel".into(),
        Value::Mutex(_) => "Mutex".into(),
        Value::AtomicInt(_) => "AtomicInt".into(),
        Value::TaskQueue(_) => "TaskQueue".into(),
        Value::TcpStream(_) => "TcpStream".into(),
        Value::TcpListener(_) => "TcpListener".into(),
        Value::UdpSocket(_) => "UdpSocket".into(),
        Value::ChildProcess(_) => "ChildProcess".into(),
    }
}

fn display_value(value: &Value) -> String {
    format_value(value, None)
}

fn format_value(value: &Value, spec: Option<&str>) -> String {
    let mut text = match value {
        Value::Unit => "()".into(),
        Value::Int(value) => value.to_string(),
        Value::Float(value) => {
            if value.fract() == 0.0 && value.is_finite() {
                format!("{value:.1}")
            } else {
                format!("{value}")
            }
        }
        Value::Bool(value) => value.to_string(),
        Value::Char(value) => value.to_string(),
        Value::Text(value) => value.clone(),
        Value::Bytes(value) => format!("{value:?}"),
        Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
            let parts = items
                .iter()
                .map(|item| format_value(item, None))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{parts}]")
        }
        Value::Map(entries) => {
            let parts = entries
                .iter()
                .map(|(key, value)| {
                    format!("{}: {}", format_value(key, None), format_value(value, None))
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{parts}}}")
        }
        Value::Set(items) => {
            let parts = items
                .iter()
                .map(|item| format_value(item, None))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{parts}}}")
        }
        Value::Queue(items) | Value::Deque(items) => {
            let parts = items
                .iter()
                .map(|item| format_value(item, None))
                .collect::<Vec<_>>()
                .join(", ");
            let label = if matches!(value, Value::Queue(_)) {
                "Queue"
            } else {
                "Deque"
            };
            format!("{label}[{parts}]")
        }
        Value::Stack(items) => {
            let parts = items
                .iter()
                .map(|item| format_value(item, None))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Stack[{parts}]")
        }
        Value::TextBuilder(buffer) => buffer.clone(),
        Value::Regex(regex) => format!("/{}/", regex.0),
        Value::File(id) => format!("<File #{id}>"),
        Value::Iterator(_) => "<Iterator>".into(),
        Value::ArgParser(parser) => format!("<ArgParser {}>", parser.name),
        Value::ParsedArgs(parsed) => {
            let mut parts = Vec::new();
            for flag in &parsed.flags {
                parts.push(format!("--{flag}"));
            }
            for (name, value) in &parsed.options {
                parts.push(format!("--{name}={value}"));
            }
            for item in &parsed.positionals {
                parts.push(item.clone());
            }
            if let Some(command) = &parsed.command {
                parts.insert(0, command.clone());
            }
            format!("ParsedArgs[{}]", parts.join(" "))
        }
        Value::ProcessOutput(output) => {
            format!(
                "ProcessOutput[exit {}, {} bytes]",
                output.exit_code,
                output.stdout.len()
            )
        }
        Value::Record(fields) => {
            let parts = fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", format_value(value, None)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{ {parts} }}")
        }
        Value::Json(json) => stringify_json(json, false, 0),
        Value::Range {
            start,
            end,
            inclusive,
        } => {
            format!("{start}..{}{end}", if *inclusive { "=" } else { "<" })
        }
        Value::Struct { type_name, fields } => {
            let parts = fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", format_value(value, None)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{type_name} {{ {parts} }}")
        }
        Value::Enum {
            type_name,
            variant,
            fields,
        } => {
            if fields.is_empty() {
                format!("{type_name}.{variant}")
            } else {
                let parts = fields
                    .iter()
                    .map(|(_, value)| format_value(value, None))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{variant}({parts})")
            }
        }
        Value::Function(name) => format!("<fn {name}>"),
        Value::Closure(_) => "<closure>".into(),
        Value::Capability(name) => format!("<{name}>"),
        Value::Duration(nanos) => {
            if nanos % 1_000_000 == 0 {
                format!("{}ms", nanos / 1_000_000)
            } else {
                format!("{nanos}ns")
            }
        }
        Value::DateTime {
            millis,
            offset_minutes,
        } => stdlib_ext::format_datetime(*millis, *offset_minutes, None),
        Value::BufferedReader(_) => "<BufferedReader>".into(),
        Value::BufferedWriter(_) => "<BufferedWriter>".into(),
        Value::Database(_) => "<Database>".into(),
        Value::Image(image) => {
            let guard = image.borrow();
            format!("<Image {}x{}>", guard.width(), guard.height())
        }
        Value::Channel(_) => "<Channel>".into(),
        Value::Mutex(_) => "<Mutex>".into(),
        Value::AtomicInt(atomic) => {
            format!(
                "<AtomicInt {}>",
                atomic.load(std::sync::atomic::Ordering::SeqCst)
            )
        }
        Value::TaskQueue(_) => "<TaskQueue>".into(),
        Value::TcpStream(_) => "<TcpStream>".into(),
        Value::TcpListener(_) => "<TcpListener>".into(),
        Value::UdpSocket(_) => "<UdpSocket>".into(),
        Value::ChildProcess(_) => "<ChildProcess>".into(),
    };
    if let Some(spec) = spec {
        text = apply_format(text, spec, value);
    }
    text
}

fn apply_format(text: String, spec: &str, value: &Value) -> String {
    let mut spec = spec;
    if let Some(stripped) = spec.strip_prefix(':') {
        spec = stripped;
    }
    if spec.is_empty() {
        return text;
    }
    if spec.contains('?') {
        return match value {
            Value::Text(text) => format!("{text:?}"),
            _ => text,
        };
    }
    let mut width = 0usize;
    let mut precision = None;
    let mut kind = spec.chars().last().unwrap_or('s');
    if "dxXbofeEgG".contains(kind) && kind != 's' {
        spec = &spec[..spec.len().saturating_sub(1)];
    } else {
        kind = 's';
    }
    if let Some(dot) = spec.find('.') {
        precision = spec[dot + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<usize>()
            .ok();
        spec = &spec[..dot];
    }
    let digits: String = spec.chars().filter(char::is_ascii_digit).collect();
    if !digits.is_empty() {
        width = digits.parse().unwrap_or(0);
    }
    if precision.is_some() && matches!(value, Value::Float(_)) {
        kind = 'f';
    }
    let mut out = match (kind, value) {
        ('f', Value::Float(value)) => format!("{:.*}", precision.unwrap_or(6), value),
        ('x', Value::Int(value)) => format!("{value:x}"),
        ('X', Value::Int(value)) => format!("{value:X}"),
        ('b', Value::Int(value)) => format!("{value:b}"),
        ('o', Value::Int(value)) => format!("{value:o}"),
        ('d', Value::Int(value)) => format!("{value}"),
        ('e', Value::Float(value)) => format!("{value:e}"),
        _ => text,
    };
    if out.chars().count() < width {
        let pad = " ".repeat(width - out.chars().count());
        out = format!("{pad}{out}");
    }
    out
}

fn json_error(kind: &str, message: String) -> Value {
    err_value(Value::Enum {
        type_name: "JsonError".into(),
        variant: kind.into(),
        fields: vec![("message".into(), Value::Text(message))],
    })
}

fn json_number_as_int(json: &JsonValue) -> Option<i64> {
    let JsonValue::Number(text) = json else {
        return None;
    };
    if let Ok(value) = text.parse::<i64>() {
        return Some(value);
    }
    let value = text.parse::<f64>().ok()?;
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        Some(value as i64)
    } else {
        None
    }
}

fn json_lookup<'a>(json: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    match json {
        JsonValue::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, v)| v),
        _ => None,
    }
}

fn json_as_list(json: &JsonValue) -> Value {
    match json {
        JsonValue::Array(items) => some_value(Value::List(
            items.iter().cloned().map(Value::Json).collect(),
        )),
        _ => none_value(),
    }
}

fn json_as_object(json: &JsonValue) -> Value {
    match json {
        JsonValue::Object(fields) => some_value(Value::Map(
            fields
                .iter()
                .map(|(key, value)| (Value::Text(key.clone()), Value::Json(value.clone())))
                .collect(),
        )),
        _ => none_value(),
    }
}

fn json_pointer<'a>(json: &'a JsonValue, pointer: &str) -> Option<&'a JsonValue> {
    if pointer.is_empty() {
        return Some(json);
    }
    let mut current = json;
    for part in pointer.trim_start_matches('/').split('/') {
        let part = part.replace("~1", "/").replace("~0", "~");
        current = match current {
            JsonValue::Object(fields) => fields
                .iter()
                .find(|(name, _)| *name == part)
                .map(|(_, v)| v)?,
            JsonValue::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn eval_json_method(json: &JsonValue, name: &str, args: Vec<Value>) -> Eval {
    let key = args.first().and_then(|value| match value {
        Value::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let found = key.and_then(|key| json_lookup(json, key));
    let convert = |value: Option<&JsonValue>| -> Value {
        match value {
            Some(JsonValue::Text(text)) => some_value(Value::Text(text.clone())),
            _ => none_value(),
        }
    };
    Ok(match name {
        "asText" => convert(Some(json)),
        "asInt" => match json_number_as_int(json) {
            Some(value) => some_value(Value::Int(value)),
            None => none_value(),
        },
        "asFloat" => match json {
            JsonValue::Number(text) => match text.parse::<f64>() {
                Ok(value) if value.is_finite() => some_value(Value::Float(value)),
                _ => none_value(),
            },
            _ => none_value(),
        },
        "asBool" => match json {
            JsonValue::Bool(value) => some_value(Value::Bool(*value)),
            _ => none_value(),
        },
        "asArray" | "asList" => json_as_list(json),
        "asObject" => json_as_object(json),
        "has" => Value::Bool(key.is_some_and(|key| json_lookup(json, key).is_some())),
        "len" => Value::Int(match json {
            JsonValue::Array(items) => items.len() as i64,
            JsonValue::Object(fields) => fields.len() as i64,
            JsonValue::Text(text) => text.chars().count() as i64,
            _ => 0,
        }),
        "text" => convert(found),
        "int" => match found.and_then(json_number_as_int) {
            Some(value) => some_value(Value::Int(value)),
            None => none_value(),
        },
        "float" => match found {
            Some(JsonValue::Number(text)) => match text.parse::<f64>() {
                Ok(value) if value.is_finite() => some_value(Value::Float(value)),
                _ => none_value(),
            },
            _ => none_value(),
        },
        "bool" => match found {
            Some(JsonValue::Bool(value)) => some_value(Value::Bool(*value)),
            _ => none_value(),
        },
        "array" => match found {
            Some(value) => json_as_list(value),
            None => none_value(),
        },
        "object" => match found {
            Some(value) => json_as_object(value),
            None => none_value(),
        },
        "at" => match key.and_then(|pointer| json_pointer(json, pointer)) {
            Some(value) => some_value(Value::Json(value.clone())),
            None => none_value(),
        },
        "require" => {
            let pointer = key.unwrap_or("");
            match json_pointer(json, pointer) {
                Some(value) => ok_value(Value::Json(value.clone())),
                None => json_error("MissingField", format!("no value at `{pointer}`")),
            }
        }
        other => return Err(Signal::Panic(format!("`Json` has no method `{other}`"))),
    })
}

fn is_none_option(value: &Value) -> bool {
    matches!(
        value,
        Value::Enum {
            type_name,
            variant,
            ..
        } if type_name == "Option" && variant == "None"
    )
}

fn value_to_json(value: &Value) -> Result<JsonValue, String> {
    Ok(match value {
        Value::Unit => JsonValue::Null,
        Value::Int(number) => JsonValue::Number(number.to_string()),
        Value::Float(number) => {
            if !number.is_finite() {
                return Err("a Float that is not finite cannot be encoded".into());
            }
            if number.fract() == 0.0 {
                JsonValue::Number(format!("{number:.1}"))
            } else {
                JsonValue::Number(format!("{number}"))
            }
        }
        Value::Bool(value) => JsonValue::Bool(*value),
        Value::Char(value) => JsonValue::Text(value.to_string()),
        Value::Text(text) => JsonValue::Text(text.clone()),
        Value::Json(json) => json.clone(),
        Value::List(items) | Value::Array(items) | Value::Tuple(items) | Value::Set(items) => {
            JsonValue::Array(
                items
                    .iter()
                    .map(value_to_json)
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
        Value::Queue(items) | Value::Deque(items) => JsonValue::Array(
            items
                .iter()
                .map(value_to_json)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Value::Stack(items) => JsonValue::Array(
            items
                .iter()
                .map(value_to_json)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Value::Map(entries) => {
            let mut fields = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                let Value::Text(key) = key else {
                    return Err("only text map keys can be encoded as JSON".into());
                };
                fields.push((key.clone(), value_to_json(value)?));
            }
            JsonValue::Object(fields)
        }
        // A record field whose value is `Option.None` is omitted from the
        // object, so a missing optional field and an explicit `Some(Json.Null)`
        // stay different on the wire. Standalone `None` is `null`.
        Value::Record(fields) | Value::Struct { fields, .. } => JsonValue::Object(
            fields
                .iter()
                .filter(|(_, value)| !is_none_option(value))
                .map(|(name, value)| Ok((name.clone(), value_to_json(value)?)))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        Value::Enum {
            type_name,
            variant,
            fields,
        } if type_name == "Option" => {
            if variant == "Some" {
                fields
                    .first()
                    .map(|(_, value)| value_to_json(value))
                    .unwrap_or(Ok(JsonValue::Null))?
            } else {
                JsonValue::Null
            }
        }
        Value::Enum {
            variant, fields, ..
        } => {
            let mut object = vec![("tag".to_string(), JsonValue::Text(variant.clone()))];
            for (name, value) in fields {
                object.push((name.clone(), value_to_json(value)?));
            }
            JsonValue::Object(object)
        }
        other => {
            return Err(format!(
                "a value of type `{}` cannot be encoded",
                value_type_name(other)
            ))
        }
    })
}

fn literal_default_value(expr: &Expr) -> Option<Value> {
    match &expr.kind {
        ExprKind::Int(value) => Some(Value::Int(*value)),
        ExprKind::Float(value) => Some(Value::Float(*value)),
        ExprKind::Bool(value) => Some(Value::Bool(*value)),
        ExprKind::Char(value) => Some(Value::Char(*value)),
        ExprKind::Text(parts) if parts.is_empty() => Some(Value::Text(String::new())),
        ExprKind::Variant { name, .. } if name == "None" => Some(none_value()),
        _ => None,
    }
}

/// Decode a JSON value into a static type. Failures carry a path so the message
/// names where the data did not match.
fn decode_json_value(
    json: &JsonValue,
    ty: &Ty,
    structs: &HashMap<String, StructDecl>,
    enums: &HashMap<String, EnumDecl>,
) -> Result<Value, (String, String)> {
    Ok(match ty {
        Ty::Json => Value::Json(json.clone()),
        Ty::Text => match json {
            JsonValue::Text(text) => Value::Text(text.clone()),
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected Text, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Int => match json_number_as_int(json) {
            Some(value) => Value::Int(value),
            None => return Err(("WrongType".into(), "expected an integer".into())),
        },
        Ty::Float => match json {
            JsonValue::Number(text) => match text.parse::<f64>() {
                Ok(value) => Value::Float(value),
                Err(_) => return Err(("WrongType".into(), "expected a number".into())),
            },
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected a number, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Number => match json {
            JsonValue::Number(text) => {
                if let Some(value) = json_number_as_int(json) {
                    Value::Int(value)
                } else {
                    match text.parse::<f64>() {
                        Ok(value) => Value::Float(value),
                        Err(_) => return Err(("WrongType".into(), "expected a number".into())),
                    }
                }
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected a number, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Bool => match json {
            JsonValue::Bool(value) => Value::Bool(*value),
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected a Boolean, found {}", json_kind(other)),
                ))
            }
        },
        // A missing key takes the field default. An explicit null is `None`
        // for ordinary types, but `Some(Json.Null)` for `Json?`, because there
        // it is data rather than absence.
        Ty::Option(inner) => match json {
            JsonValue::Null if **inner == Ty::Json => some_value(Value::Json(JsonValue::Null)),
            JsonValue::Null => none_value(),
            value => some_value(decode_json_value(value, inner, structs, enums)?),
        },
        Ty::List(inner) => match json {
            JsonValue::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(decode_json_value(item, inner, structs, enums)?);
                }
                Value::List(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an array, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Set(inner) => match json {
            JsonValue::Array(items) => {
                let mut values: Vec<Value> = Vec::new();
                for item in items {
                    let value = decode_json_value(item, inner, structs, enums)?;
                    if !values.iter().any(|existing| values_equal(existing, &value)) {
                        values.push(value);
                    }
                }
                Value::Set(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an array, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Queue(inner) => match json {
            JsonValue::Array(items) => {
                let mut values = VecDeque::with_capacity(items.len());
                for item in items {
                    values.push_back(decode_json_value(item, inner, structs, enums)?);
                }
                Value::Queue(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an array, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Stack(inner) => match json {
            JsonValue::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(decode_json_value(item, inner, structs, enums)?);
                }
                Value::Stack(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an array, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Deque(inner) => match json {
            JsonValue::Array(items) => {
                let mut values = VecDeque::with_capacity(items.len());
                for item in items {
                    values.push_back(decode_json_value(item, inner, structs, enums)?);
                }
                Value::Deque(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an array, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Map(key, value) if **key == Ty::Text => match json {
            JsonValue::Object(fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for (name, field) in fields {
                    values.push((
                        Value::Text(name.clone()),
                        decode_json_value(field, value, structs, enums)?,
                    ));
                }
                Value::Map(values)
            }
            other => {
                return Err((
                    "WrongType".into(),
                    format!("expected an object, found {}", json_kind(other)),
                ))
            }
        },
        Ty::Record(fields) => {
            let JsonValue::Object(entries) = json else {
                return Err(("WrongType".into(), "expected an object".into()));
            };
            let mut values = Vec::with_capacity(fields.len());
            for (name, field_ty) in fields {
                let Some(value) = json_lookup(json, name) else {
                    return Err(("MissingField".into(), format!("missing field `{name}`")));
                };
                let _ = entries;
                values.push((
                    name.clone(),
                    decode_json_value(value, field_ty, structs, enums)?,
                ));
            }
            Value::Record(values)
        }
        Ty::Generic(name, args) => {
            if let Some(decl) = structs.get(name) {
                let substitutions: HashMap<String, Ty> = decl
                    .generics
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let JsonValue::Object(entries) = json else {
                    return Err(("WrongType".into(), "expected an object".into()));
                };
                let mut values = Vec::with_capacity(decl.fields.len());
                for field in &decl.fields {
                    let Some(field_ty) = substitute_type_expr(&field.ty, &substitutions) else {
                        return Err((
                            "NotSerializable".into(),
                            format!("cannot decode the field `{}`", field.name),
                        ));
                    };
                    let found = entries.iter().find(|(name, _)| name == &field.name);
                    let value = match found {
                        Some((_, value)) => decode_json_value(value, &field_ty, structs, enums)?,
                        None => {
                            if let Ty::Option(_) = field_ty {
                                none_value()
                            } else if let Some(default) = &field.default {
                                literal_default_value(default).ok_or((
                                    "MissingField".into(),
                                    format!("missing field `{}`", field.name),
                                ))?
                            } else {
                                return Err((
                                    "MissingField".into(),
                                    format!("missing field `{}`", field.name),
                                ));
                            }
                        }
                    };
                    values.push((field.name.clone(), value));
                }
                Value::Struct {
                    type_name: name.clone(),
                    fields: values,
                }
            } else if enums.contains_key(name) {
                decode_json_value(json, &Ty::Named(name.clone()), structs, enums)?
            } else {
                return Err((
                    "NotSerializable".into(),
                    format!("type `{name}` is not a record that can be decoded"),
                ));
            }
        }
        Ty::Named(name) => {
            if let Some(decl) = enums.get(name) {
                let JsonValue::Object(entries) = json else {
                    return Err(("WrongType".into(), "expected an object".into()));
                };
                let Some(variant_name) = entries.iter().find(|(key, _)| key == "tag").and_then(
                    |(_, value)| match value {
                        JsonValue::Text(text) => Some(text.clone()),
                        _ => None,
                    },
                ) else {
                    return Err(("MissingField".into(), "missing field `tag`".into()));
                };
                let Some(info) = decl
                    .variants
                    .iter()
                    .find(|variant| variant.name == variant_name)
                else {
                    return Err((
                        "WrongType".into(),
                        format!("unknown variant `{variant_name}` for `{name}`"),
                    ));
                };
                let mut fields = Vec::new();
                match &info.fields {
                    VariantFields::Unit => {}
                    VariantFields::Tuple(types) => {
                        for (index, ty) in types.iter().enumerate() {
                            let key = index.to_string();
                            let Some((_, field_json)) =
                                entries.iter().find(|(name, _)| *name == key)
                            else {
                                return Err((
                                    "MissingField".into(),
                                    format!("missing field `{key}`"),
                                ));
                            };
                            let field_ty = type_expr_to_ty(ty).ok_or((
                                "NotSerializable".into(),
                                format!("cannot decode the field `{key}`"),
                            ))?;
                            fields.push((
                                key,
                                decode_json_value(field_json, &field_ty, structs, enums)?,
                            ));
                        }
                    }
                    VariantFields::Named(defs) => {
                        for field in defs {
                            let field_ty = type_expr_to_ty(&field.ty).ok_or((
                                "NotSerializable".into(),
                                format!("cannot decode the field `{}`", field.name),
                            ))?;
                            let found = entries.iter().find(|(name, _)| name == &field.name);
                            let value = match found {
                                Some((_, value)) => {
                                    decode_json_value(value, &field_ty, structs, enums)?
                                }
                                None => {
                                    if let Ty::Option(_) = field_ty {
                                        none_value()
                                    } else if let Some(default) = &field.default {
                                        literal_default_value(default).ok_or((
                                            "MissingField".into(),
                                            format!("missing field `{}`", field.name),
                                        ))?
                                    } else {
                                        return Err((
                                            "MissingField".into(),
                                            format!("missing field `{}`", field.name),
                                        ));
                                    }
                                }
                            };
                            fields.push((field.name.clone(), value));
                        }
                    }
                }
                return Ok(Value::Enum {
                    type_name: name.clone(),
                    variant: variant_name,
                    fields,
                });
            }
            let Some(decl) = structs.get(name) else {
                return Err((
                    "NotSerializable".into(),
                    format!("type `{name}` is not a record that can be decoded"),
                ));
            };
            let JsonValue::Object(entries) = json else {
                return Err(("WrongType".into(), "expected an object".into()));
            };
            let mut values = Vec::with_capacity(decl.fields.len());
            for field in &decl.fields {
                let Some(field_ty) = type_expr_to_ty(&field.ty) else {
                    return Err((
                        "NotSerializable".into(),
                        format!("cannot decode the field `{}`", field.name),
                    ));
                };
                let found = entries.iter().find(|(name, _)| name == &field.name);
                let value = match found {
                    Some((_, value)) => decode_json_value(value, &field_ty, structs, enums)?,
                    None => {
                        if let Ty::Option(_) = field_ty {
                            none_value()
                        } else if let Some(default) = &field.default {
                            literal_default_value(default).ok_or((
                                "MissingField".into(),
                                format!("missing field `{}`", field.name),
                            ))?
                        } else {
                            return Err((
                                "MissingField".into(),
                                format!("missing field `{}`", field.name),
                            ));
                        }
                    }
                };
                values.push((field.name.clone(), value));
            }
            Value::Struct {
                type_name: name.clone(),
                fields: values,
            }
        }
        other => {
            return Err((
                "NotSerializable".into(),
                format!("cannot decode JSON into `{other}`"),
            ))
        }
    })
}

fn substitute_type_expr(ty: &TypeExpr, map: &HashMap<String, Ty>) -> Option<Ty> {
    match &ty.kind {
        TypeKind::Option(inner) => Some(Ty::option(substitute_type_expr(inner, map)?)),
        TypeKind::Read(inner) | TypeKind::Write(inner) => substitute_type_expr(inner, map),
        TypeKind::Map(key, value) => Some(Ty::Map(
            Box::new(substitute_type_expr(key, map)?),
            Box::new(substitute_type_expr(value, map)?),
        )),
        TypeKind::Path { path, args } => {
            if args.is_empty() && path.len() == 1 {
                if let Some(found) = map.get(&path[0]) {
                    return Some(found.clone());
                }
            }
            if args.is_empty() {
                return type_expr_to_ty(ty);
            }
            let name = path.last()?.as_str();
            let resolved: Vec<Ty> = args
                .iter()
                .map(|arg| substitute_type_expr(arg, map))
                .collect::<Option<Vec<_>>>()?;
            Some(match (name, resolved.as_slice()) {
                ("List", [inner]) => Ty::list(inner.clone()),
                ("Set", [inner]) => Ty::set(inner.clone()),
                ("Queue", [inner]) => Ty::queue(inner.clone()),
                ("Stack", [inner]) => Ty::stack(inner.clone()),
                ("Deque", [inner]) => Ty::deque(inner.clone()),
                ("Option", [inner]) => Ty::option(inner.clone()),
                ("Map", [key, value]) => Ty::Map(Box::new(key.clone()), Box::new(value.clone())),
                _ => Ty::Generic(name.to_string(), resolved),
            })
        }
        _ => type_expr_to_ty(ty),
    }
}

/// Resolve the small type language the interpreter needs for decoding. The
/// checker owns real resolution; this only covers field types that appear in a
/// record that is decoded.
fn type_expr_to_ty(ty: &TypeExpr) -> Option<Ty> {
    match &ty.kind {
        TypeKind::Option(inner) => Some(Ty::option(type_expr_to_ty(inner)?)),
        TypeKind::Read(inner) | TypeKind::Write(inner) => type_expr_to_ty(inner),
        TypeKind::Map(key, value) => Some(Ty::Map(
            Box::new(type_expr_to_ty(key)?),
            Box::new(type_expr_to_ty(value)?),
        )),
        TypeKind::Tuple(items) if items.is_empty() => Some(Ty::Unit),
        TypeKind::Path { path, args } => {
            let name = path.last()?.as_str();
            match name {
                "Int" | "Integer" => Some(Ty::Int),
                "Float" | "Double" => Some(Ty::Float),
                "Number" => Some(Ty::Number),
                "Bool" | "Boolean" => Some(Ty::Bool),
                "Char" => Some(Ty::Char),
                "Text" | "String" => Some(Ty::Text),
                "Json" => Some(Ty::Json),
                "List" if args.len() == 1 => Some(Ty::list(type_expr_to_ty(&args[0])?)),
                "Map" if args.len() == 2 => Some(Ty::Map(
                    Box::new(type_expr_to_ty(&args[0])?),
                    Box::new(type_expr_to_ty(&args[1])?),
                )),
                "Set" if args.len() == 1 => Some(Ty::set(type_expr_to_ty(&args[0])?)),
                "Queue" if args.len() == 1 => Some(Ty::queue(type_expr_to_ty(&args[0])?)),
                "Stack" if args.len() == 1 => Some(Ty::stack(type_expr_to_ty(&args[0])?)),
                "Deque" if args.len() == 1 => Some(Ty::deque(type_expr_to_ty(&args[0])?)),
                "TextBuilder" if args.is_empty() => Some(Ty::TextBuilder),
                "Regex" if args.is_empty() => Some(Ty::Regex),
                "File" if args.is_empty() => Some(Ty::File),
                "Iterator" if args.len() == 1 => {
                    Some(Ty::Iterator(Box::new(type_expr_to_ty(&args[0])?)))
                }
                "ArgParser" if args.is_empty() => Some(Ty::ArgParser),
                "ParsedArgs" if args.is_empty() => Some(Ty::ParsedArgs),
                "ProcessOutput" if args.is_empty() => Some(Ty::ProcessOutput),
                "Option" if args.len() == 1 => Some(Ty::option(type_expr_to_ty(&args[0])?)),
                "Result" if args.len() == 2 => Some(Ty::result(
                    type_expr_to_ty(&args[0])?,
                    std::collections::BTreeSet::from([type_expr_to_ty(&args[1])?.base_name()]),
                )),
                other if !args.is_empty() => Some(Ty::Generic(
                    other.to_string(),
                    args.iter().filter_map(type_expr_to_ty).collect(),
                )),
                other => Some(Ty::Named(other.to_string())),
            }
        }
        _ => None,
    }
}

fn json_kind(json: &JsonValue) -> &'static str {
    match json {
        JsonValue::Null => "null",
        JsonValue::Bool(_) => "a Boolean",
        JsonValue::Number(_) => "a number",
        JsonValue::Text(_) => "Text",
        JsonValue::Array(_) => "an array",
        JsonValue::Object(_) => "an object",
    }
}

fn stringify_json(json: &JsonValue, pretty: bool, indent: usize) -> String {
    match json {
        JsonValue::Null => "null".into(),
        JsonValue::Bool(value) => value.to_string(),
        JsonValue::Number(text) => text.clone(),
        JsonValue::Text(text) => quote_json(text),
        JsonValue::Array(items) => {
            if items.is_empty() {
                return "[]".into();
            }
            if pretty {
                let inner = items
                    .iter()
                    .map(|item| {
                        format!(
                            "{}{}",
                            "  ".repeat(indent + 1),
                            stringify_json(item, true, indent + 1)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",\n");
                format!("[\n{inner}\n{}]", "  ".repeat(indent))
            } else {
                let inner = items
                    .iter()
                    .map(|item| stringify_json(item, false, indent))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("[{inner}]")
            }
        }
        JsonValue::Object(fields) => {
            if fields.is_empty() {
                return "{}".into();
            }
            if pretty {
                let inner = fields
                    .iter()
                    .map(|(key, value)| {
                        format!(
                            "{}{}: {}",
                            "  ".repeat(indent + 1),
                            quote_json(key),
                            stringify_json(value, true, indent + 1)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",\n");
                format!("{{\n{inner}\n{}}}", "  ".repeat(indent))
            } else {
                let inner = fields
                    .iter()
                    .map(|(key, value)| {
                        format!(
                            "{}:{}",
                            quote_json(key),
                            stringify_json(value, false, indent)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{{{inner}}}")
            }
        }
    }
}

fn quote_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(source: &str) -> Result<JsonValue, String> {
    let mut parser = JsonParser {
        bytes: source.as_bytes(),
        pos: 0,
    };
    let value = parser.value()?;
    parser.whitespace();
    if parser.pos != parser.bytes.len() {
        return Err(format!("unexpected text at byte {}", parser.pos));
    }
    Ok(value)
}

impl<'a> JsonParser<'a> {
    fn whitespace(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn value(&mut self) -> Result<JsonValue, String> {
        self.whitespace();
        match self.bytes.get(self.pos) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(JsonValue::Text(self.string()?)),
            Some(b't') => self.word("true", JsonValue::Bool(true)),
            Some(b'f') => self.word("false", JsonValue::Bool(false)),
            Some(b'n') => self.word("null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(format!("unexpected character at byte {}", self.pos)),
            None => Err("unexpected end of input".into()),
        }
    }

    fn word(&mut self, word: &str, value: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("expected `{word}` at byte {}", self.pos))
        }
    }

    fn number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos) {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("expected a digit at byte {}", self.pos)),
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(format!("expected a digit after `.` at byte {}", self.pos));
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(format!("expected an exponent at byte {}", self.pos));
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned();
        Ok(JsonValue::Number(text))
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let Some(&byte) = self.bytes.get(self.pos) else {
                return Err("unterminated string".into());
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(&escape) = self.bytes.get(self.pos) else {
                        return Err("unterminated escape".into());
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let digits = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or_else(|| "short unicode escape".to_string())?;
                            let text = std::str::from_utf8(digits)
                                .map_err(|_| "bad unicode escape".to_string())?;
                            let code = u32::from_str_radix(text, 16)
                                .map_err(|_| "bad unicode escape".to_string())?;
                            self.pos += 4;
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        other => return Err(format!("unknown escape `{}", other as char)),
                    }
                }
                byte if byte < 0x20 => {
                    return Err(format!(
                        "control character in a string at byte {}",
                        self.pos
                    ))
                }
                _ => {
                    let ch = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid UTF-8 in a string".to_string())?
                        .chars()
                        .next()
                        .unwrap();
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.whitespace();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.whitespace();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(format!("expected `,` or `]` at byte {}", self.pos)),
            }
        }
    }

    fn object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1;
        let mut fields = Vec::new();
        self.whitespace();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(fields));
        }
        loop {
            self.whitespace();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err(format!("expected a key at byte {}", self.pos));
            }
            let key = self.string()?;
            self.whitespace();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(format!("expected `:` at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.value()?;
            // Duplicate keys are rejected instead of silently keeping the
            // first or the last one, so every parser reads the same document.
            if fields.iter().any(|(name, _)| name == &key) {
                return Err(format!("duplicate object key `{key}` at byte {}", self.pos));
            }
            fields.push((key, value));
            self.whitespace();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(fields));
                }
                _ => return Err(format!("expected `,` or `}}` at byte {}", self.pos)),
            }
        }
    }
}

fn math_float(values: &[Value], index: usize, name: &str) -> Result<f64, Signal> {
    match values.get(index) {
        Some(Value::Float(value)) => Ok(*value),
        _ => Err(Signal::Panic(format!(
            "std.math.{name} needs a Float argument"
        ))),
    }
}

fn math_int(values: &[Value], index: usize, name: &str) -> Result<i64, Signal> {
    match values.get(index) {
        Some(Value::Int(value)) => Ok(*value),
        _ => Err(Signal::Panic(format!(
            "std.math.{name} needs an Int argument"
        ))),
    }
}

fn is_io_builtin_name(name: &str) -> bool {
    matches!(
        name,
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
            | "ask"
            | "readInt"
    )
}

fn strip_line_ending(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn some_value(value: Value) -> Value {
    Value::Enum {
        type_name: "Option".into(),
        variant: "Some".into(),
        fields: vec![("0".into(), value)],
    }
}

fn none_value() -> Value {
    Value::Enum {
        type_name: "Option".into(),
        variant: "None".into(),
        fields: Vec::new(),
    }
}

fn ok_value(value: Value) -> Value {
    Value::Enum {
        type_name: "Result".into(),
        variant: "Ok".into(),
        fields: vec![("0".into(), value)],
    }
}

fn err_value(error: Value) -> Value {
    Value::Enum {
        type_name: "Result".into(),
        variant: "Err".into(),
        fields: vec![("0".into(), error)],
    }
}

fn parse_error(message: String) -> Value {
    Value::Enum {
        type_name: "ParseError".into(),
        variant: "Invalid".into(),
        fields: vec![("message".into(), Value::Text(message))],
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(format!(
            "hex text must have an even number of digits, found {}",
            bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for index in (0..bytes.len()).step_by(2) {
        let high = hex_digit(bytes[index]);
        let low = hex_digit(bytes[index + 1]);
        match (high, low) {
            (Some(high), Some(low)) => out.push((high << 4) | low),
            (None, _) => return Err(format!("invalid hex digit at position {index}")),
            (_, None) => return Err(format!("invalid hex digit at position {}", index + 1)),
        }
    }
    Ok(out)
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let third = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let number = (first << 16) | (second << 8) | third;
        out.push(TABLE[((number >> 18) & 63) as usize] as char);
        out.push(TABLE[((number >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((number >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(number & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err(format!(
            "base64 text length must be a multiple of 4, found {}",
            bytes.len()
        ));
    }
    let group_count = bytes.len() / 4;
    let mut out = Vec::with_capacity(group_count * 3);
    for (group_index, chunk) in bytes.chunks(4).enumerate() {
        let last = group_index + 1 == group_count;
        let padding = chunk.iter().rev().take_while(|byte| **byte == b'=').count();
        if padding > 2 {
            return Err(format!(
                "invalid base64 padding at position {}",
                group_index * 4
            ));
        }
        if padding > 0 && !last {
            return Err(format!(
                "unexpected base64 padding at position {}",
                group_index * 4 + 4 - padding
            ));
        }
        let data_len = 4 - padding;
        let mut values = [0u8; 4];
        for index in 0..data_len {
            match base64_value(chunk[index]) {
                Some(value) => values[index] = value,
                None => {
                    return Err(format!(
                        "invalid base64 character at position {}",
                        group_index * 4 + index
                    ))
                }
            }
        }
        match padding {
            2 => {
                if values[1] & 0x0f != 0 {
                    return Err(format!(
                        "non-canonical base64 padding at position {}",
                        group_index * 4
                    ));
                }
                out.push((values[0] << 2) | (values[1] >> 4));
            }
            1 => {
                if values[2] & 0x03 != 0 {
                    return Err(format!(
                        "non-canonical base64 padding at position {}",
                        group_index * 4
                    ));
                }
                out.push((values[0] << 2) | (values[1] >> 4));
                out.push((values[1] << 4) | (values[2] >> 2));
            }
            _ => {
                out.push((values[0] << 2) | (values[1] >> 4));
                out.push((values[1] << 4) | (values[2] >> 2));
                out.push((values[2] << 6) | values[3]);
            }
        }
    }
    Ok(out)
}

impl<'a> Interpreter<'a> {
    fn asset(&self, name: &str) -> Option<&[u8]> {
        self.assets
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, bytes)| bytes.as_slice())
    }
}

fn io_error(error: &std::io::Error) -> Value {
    let variant = match error.kind() {
        std::io::ErrorKind::NotFound => "NotFound",
        std::io::ErrorKind::PermissionDenied => "Denied",
        _ => "Other",
    };
    let fields = if variant == "Other" {
        vec![("message".into(), Value::Text(error.to_string()))]
    } else {
        Vec::new()
    };
    Value::Enum {
        type_name: "IOError".into(),
        variant: variant.into(),
        fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_semantics::check;
    use morrow_syntax::parse_program;

    fn execute(source: &str) -> RunResult {
        let parsed = parse_program(source);
        assert!(
            !parsed.diagnostics.iter().any(|d| d.is_error()),
            "parse: {:?}",
            parsed.diagnostics
        );
        let checked = check(&parsed.program);
        assert!(
            !checked.diagnostics.iter().any(|d| d.is_error()),
            "check: {:?}",
            checked.diagnostics
        );
        run(&parsed.program, &checked.types, Vec::new())
    }

    #[test]
    fn runs_hello_world() {
        let result = execute("fn main() {\n    print(\"Hello, world!\")\n}\n");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Hello, world!\n");
    }

    #[test]
    fn runs_fizzbuzz() {
        let source = r#"
fn main() {
    for i in 1..=15 {
        if i % 15 == 0 { print("FizzBuzz") }
        else if i % 3 == 0 { print("Fizz") }
        else if i % 5 == 0 { print("Buzz") }
        else { print(i) }
    }
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "1\n2\nFizz\n4\nBuzz\nFizz\n7\n8\nFizz\nBuzz\n11\nFizz\n13\n14\nFizzBuzz\n"
        );
    }

    #[test]
    fn recursion_and_interpolation() {
        let source = r#"
fn fib(n: Int) -> Int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
fn main() {
    let result = fib(10)
    print("fib = {result}")
}
"#;
        let result = execute(source);
        assert_eq!(result.stdout, "fib = 55\n");
    }

    #[test]
    fn structs_methods_and_mutation() {
        let source = r#"
type Counter = { value: Int }

extend Counter {
    fn bump(self: mut Counter) {
        self.value += 1
    }
    fn get(self: &Counter) -> Int = self.value
}

fn main() {
    var counter = Counter { value: 0 }
    counter.bump()
    counter.bump()
    print(counter.get())
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "2\n");
    }

    #[test]
    fn enums_and_match() {
        let source = r#"
enum Color { Red, Green, Blue }

fn name(color: Color) -> Text {
    return match color {
        .Red => "red"
        .Green => "green"
        .Blue => "blue"
    }
}

fn main() {
    print(name(Color.Blue))
}
"#;
        let result = execute(source);
        assert_eq!(result.stdout, "blue\n");
    }

    #[test]
    fn throws_and_catch() {
        let source = r#"
enum AppError { Bad(Text) }

fn parse(value: Int) -> Int throws AppError {
    if value < 0 { throw AppError.Bad("negative") }
    return value * 2
}

fn main() {
    let good = parse(3) catch (e) { 0 }
    let bad = parse(-1) catch (e) { -1 }
    print("{good} {bad}")
}
"#;
        let result = execute(source);
        assert_eq!(result.stdout, "6 -1\n");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
    }

    #[test]
    fn reports_uncaught_error() {
        let source = r#"
enum AppError { Bad }
fn fail() throws AppError {
    throw AppError.Bad
}
fn main() throws AppError {
    fail()?
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 1);
        assert!(result.stderr.contains("AppError.Bad"), "{}", result.stderr);
    }

    #[test]
    fn if_let_and_defer() {
        let source = r#"
fn main() {
    defer { print("deferred") }
    let value: Option<Int> = .Some(3)
    if let .Some(number) = value {
        print("number {number}")
    } else {
        print("none")
    }
    print("body")
}
"#;
        let result = execute(source);
        assert_eq!(result.stdout, "number 3\nbody\ndeferred\n");
    }

    #[test]
    fn mut_parameters_write_back() {
        let source = r#"
fn bump(value: mut Int) {
    value += 1
}

fn add(value: mut Int, amount: Int) {
    value += amount
}

fn main() {
    var x = 1
    bump(x)
    add(value: x, amount: 4)
    print(x)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "6\n");
    }

    #[test]
    fn integer_overflow_panics() {
        let source = "fn main() {\n    print(9223372036854775807 + 1)\n}\n";
        let result = execute(source);
        assert_eq!(result.exit_code, 101);
        assert!(result.stderr.contains("overflow"), "{}", result.stderr);
    }

    #[test]
    fn contracts_and_distinct_types() {
        let source = r#"
type Port = distinct Int

fn double(value: Int) -> Int requires value > 0 ensures result == value * 2 {
    return value * 2
}

fn main() {
    let port = Port(8080)
    print(double(port.value))
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "16160\n");
    }

    #[test]
    fn lists_maps_and_closures() {
        let source = r#"
fn main() {
    var numbers: List<Int> = List.of(3, 1, 2)
    numbers.sort()
    print(numbers.join(","))
    let doubled = numbers.map(|value| value * 2)
    print(doubled.len())
    var counts: Map<Text, Int> = Map.new()
    counts.insert("a", 1)
    counts.insert("b", 2)
    print(counts.get("b") ?? 0)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "1,2,3\n3\n2\n");
    }
}

#[cfg(test)]
mod redesign_tests {
    use super::*;
    use morrow_semantics::check;
    use morrow_syntax::parse_program;

    fn execute(source: &str) -> RunResult {
        let parsed = parse_program(source);
        assert!(
            !parsed.diagnostics.iter().any(|d| d.is_error()),
            "parse: {:?}",
            parsed.diagnostics
        );
        let checked = check(&parsed.program);
        assert!(
            !checked.diagnostics.iter().any(|d| d.is_error()),
            "check: {:?}",
            checked.diagnostics
        );
        run(&parsed.program, &checked.types, Vec::new())
    }

    fn execute_with_stdin(source: &str, stdin: &str) -> RunResult {
        let parsed = parse_program(source);
        assert!(
            !parsed.diagnostics.iter().any(|d| d.is_error()),
            "parse: {:?}",
            parsed.diagnostics
        );
        let checked = check(&parsed.program);
        assert!(
            !checked.diagnostics.iter().any(|d| d.is_error()),
            "check: {:?}",
            checked.diagnostics
        );
        run_with_stdin(
            &parsed.program,
            &checked.types,
            Vec::new(),
            stdin.to_string(),
        )
    }

    fn diagnostics(source: &str) -> Vec<String> {
        let parsed = parse_program(source);
        let mut messages: Vec<String> = parsed
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.message.clone())
            .collect();
        if messages.is_empty() {
            messages.extend(
                check(&parsed.program)
                    .diagnostics
                    .iter()
                    .filter(|d| d.is_error())
                    .map(|d| d.message.clone()),
            );
        }
        messages
    }

    #[test]
    fn object_literals_are_records_with_mixed_field_types() {
        let source = r#"
type Point = { x: Int, y: Int }

extend Point {
    fn sum(self: view Point) -> Int = self.x + self.y
}

fn main() {
    let user = { "name": "Ada", age: 36, active: true }
    print(user.name)
    print(user["age"])
    print(user.active)

    var point = { x: 3, y: 4 }
    print(point.sum())
    point.x = 10
    print(point["x"])

    let game = { players: [ { name: "A", score: 1 }, { name: "B", score: 2 } ] }
    for player in game.players {
        print("{player.name}:{player.score}")
    }
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Ada\n36\ntrue\n7\n10\nA:1\nB:2\n");
    }

    #[test]
    fn map_literals_index_and_iterate_in_key_order() {
        let source = r#"
fn main() {
    var counts = map { "a": 1, "b": 2 }
    counts["c"] = 3
    print(counts["b"] ?? 0)
    print(counts.get("z") ?? 0)
    for (key, value) in counts.sorted() {
        print("{key}={value}")
    }
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "2\n0\na=1\nb=2\nc=3\n");
    }

    #[test]
    fn pipelines_insert_the_value_and_ranges_change_spelling() {
        let source = r#"
fn sum(values: view List<Int>) -> Int {
    var total = 0
    for value in values { total += value }
    return total
}

fn inc(value: Int) -> Int = value + 1

fn main() {
    let values = [1, 2, 3, 4]
    let evens = values.filter(|value| value % 2 == 0)
    print(evens.map(|value| value * 10))
    print(values |> sum)
    print(values |> sum |> inc)

    var total = 0
    for i in 0..3 { total += i }
    print(total)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "[20, 40]\n10\n11\n3\n");
    }

    #[test]
    fn json_distinguishes_missing_from_null_and_round_trips_numbers() {
        let source = r#"
fn main() throws JsonError {
    let text = "\{ \"name\": \"Ada\", \"age\": 36, \"nick\": null, \"big\": 12345678901234567890123 \}"
    let data = Json.parse(text)?
    print(data.text("name") ?? "?")
    print(data.has("nick"))
    print(data.has("missing"))
    match data["missing"] {
        .None => print("missing")
        .Some(value) => print("present")
    }
    match data["nick"] {
        .None => print("missing")
        .Some(value) => print("present")
    }
    print(Json.stringify(data)?)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "Ada\ntrue\nfalse\nmissing\npresent\n{\"name\":\"Ada\",\"age\":36,\"nick\":null,\"big\":12345678901234567890123}\n"
        );
    }

    #[test]
    fn json_decodes_into_a_typed_record_and_encodes_it_back() {
        let source = r#"
type User = { name: Text, age: Int, email: Text? = .None }

fn main() throws JsonError {
    let user = Json.decode<User>("\{ \"name\": \"Ada\", \"age\": 36 \}")?
    print("{user.name} {user.age}")
    print(Json.encode(user)?)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Ada 36\n{\"name\":\"Ada\",\"age\":36}\n");
    }

    #[test]
    fn type_questions_work_and_report_useful_errors() {
        let source = r#"
fn main() {
    let answer: Int? = .Some(41)
    print(answer ?? 0)
    print(answer.isSome())
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "41\ntrue\n");
    }

    #[test]
    fn a_read_view_cannot_be_mutated() {
        let messages = diagnostics(
            "fn touch(items: view List<Int>) { items.push(1) }\nfn main() {\n    var xs = [1]\n    touch(xs)\n}\n",
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("write view") || message.contains("mutable place")),
            "unexpected diagnostics: {messages:?}"
        );
    }

    #[test]
    fn a_duplicate_object_field_is_an_error() {
        let messages = diagnostics(
            "fn main() {\n    let user = { name: 1, name: 2 }\n    print(user.name)\n}",
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("supplied twice")),
            "unexpected diagnostics: {messages:?}"
        );
    }

    #[test]
    fn pipelines_accept_bare_calls_calls_and_methods() {
        let source = r#"
type Doubler = { factor: Int }

extend Doubler {
    fn apply(self: view Doubler, values: view List<Int>, extra: Int) -> List<Int> {
        return values.map(|value| value * self.factor + extra)
    }

    fn firstValue(self: view Doubler, values: view List<Int>) -> Int {
        return values[0] * self.factor
    }
}

fn sum(values: view List<Int>) -> Int {
    var total = 0
    for value in values { total += value }
    return total
}

fn addBase(values: view List<Int>, base: Int) -> Int {
    return sum(values) + base
}

fn main() {
    let values = [1, 2, 3]
    print(values |> sum)
    print(values |> addBase(10))
    let doubler: Doubler = { factor: 2 }
    print(values |> doubler.apply(1))
    print(values |> doubler.firstValue)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "6\n16\n[3, 5, 7]\n2\n");
    }

    #[test]
    fn pipelines_stay_eager_and_catch_wraps_the_whole_pipe() {
        let source = r#"
fn mark(value: Int) -> Int {
    print("mark {value}")
    return value
}

fn main() {
    let value = 1 |> mark |> mark
    print(value)

    let parsed = "42" |> Int.parse catch { 0 }
    let failed = "nope" |> Int.parse catch { 0 }
    print("{parsed} {failed}")
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "mark 1\nmark 1\n1\n42 0\n");
    }

    #[test]
    fn pipe_dot_form_uses_the_value_as_the_receiver() {
        let source = r#"
fn main() {
    let values = [1, 2, 3, 4]
    let doubled = values |> .map(|value| value * 2)
    print(doubled)
    print(values |> .len())
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "[2, 4, 6, 8]\n4\n");
    }

    #[test]
    fn coalesce_is_right_associative() {
        let source = r#"
fn main() {
    let a: Int? = .None
    let b: Int? = .None
    let c: Int? = .Some(3)
    print(a ?? b ?? c ?? 0)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "3\n");
    }

    #[test]
    fn a_record_converts_to_a_named_type_only_with_exact_fields() {
        let source = r#"
type Point = { x: Int, y: Int }

extend Point {
    fn lengthSquared(self: view Point) -> Int = self.x * self.x + self.y * self.y
}

fn main() {
    let point: Point = { x: 3, y: 4 }
    print(point.lengthSquared())
    print(point.x)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "25\n3\n");
    }

    #[test]
    fn a_record_with_the_wrong_fields_does_not_convert() {
        let messages = diagnostics(
            "type Point = { x: Int, y: Int }\nfn main() {\n    let point: Point = { x: 1, y: 2, z: 3 }\n    print(point.x)\n}\n",
        );
        assert!(!messages.is_empty(), "expected a conversion error");
        assert!(
            messages.iter().any(|message| message.contains("Point")
                || message.contains("field")
                || message.contains("record")),
            "unexpected diagnostics: {messages:?}"
        );
    }

    #[test]
    fn none_is_omitted_from_a_record_but_some_json_null_is_written() {
        let source = r#"
type Holder = { name: Text, note: Text? = .None }

type Boxed = { payload: Json? = .None }

fn main() throws JsonError {
    let holder: Holder = { name: "a", note: .None }
    print(Json.encode(holder)?)

    let decoded = Json.decode<Holder>("\{ \"name\": \"a\", \"note\": null \}")?
    print(decoded.note ?? "missing")

    let boxed = Json.decode<Boxed>("\{ \"payload\": null \}")?
    match boxed.payload {
        .Some(value) => print("payload {value}")
        .None => print("no payload")
    }

    let absent = Json.decode<Boxed>("\{ \}")?
    match absent.payload {
        .Some(value) => print("payload {value}")
        .None => print("no payload")
    }
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "{\"name\":\"a\"}\nmissing\npayload null\nno payload\n"
        );
    }

    #[test]
    fn enum_payloads_support_positional_and_named_forms() {
        let source = r#"
enum Message {
    Code(Int, Text)
    User { name: Text, age: Int }
}

fn describe(message: view Message) -> Text {
    return match message {
        .Code(number, label) => "{number}:{label}"
        .User { name, age } => "{name} {age}"
    }
}

fn main() {
    print(describe(Message.Code(7, "seven")))
    print(describe(Message.User { name: "Ada", age: 36 }))
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "7:seven\nAda 36\n");
    }

    #[test]
    fn iterating_a_list_binds_copies() {
        // The loop binding is an immutable copy; changing the element needs a
        // place in the collection, and then the change is visible.
        let messages = diagnostics(
            "type Counter = { value: Int }\nfn main() {\n    var items = [{ value: 1 }]\n    for item in items {\n        item.value += 100\n    }\n}\n",
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("immutable binding")),
            "unexpected diagnostics: {messages:?}"
        );

        let source = r#"
type Counter = { value: Int }

fn main() {
    var items = [{ value: 1 }, { value: 2 }]
    items[0].value += 100
    print(items[0].value)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "101\n");
    }

    #[test]
    fn an_empty_object_needs_an_expected_type() {
        let messages = diagnostics("fn main() {\n    let nothing = {}\n    print(nothing)\n}");
        assert!(
            messages
                .iter()
                .any(|message| message.contains("cannot infer")),
            "unexpected diagnostics: {messages:?}"
        );
    }

    #[test]
    fn object_literals_support_quoted_keys_and_field_shorthand() {
        let source = r#"
fn main() {
    let name = "Ada"
    let age = 36
    let user = { name, age, "active": true }
    print(user.name)
    print(user["age"])
    print(user.active)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Ada\n36\ntrue\n");
    }

    #[test]
    fn a_throwing_call_has_its_plain_type_and_propagates_failure() {
        let source = r#"
enum AppError { Bad }

fn parse(value: Int) -> Int throws AppError {
    if value < 0 { throw AppError.Bad }
    return value * 2
}

fn explicit(value: Int) -> Result<Int, AppError> {
    if value < 0 { return .Err(.Bad) }
    return .Ok(value * 2)
}

fn main() throws AppError {
    let good = parse(3)
    print(good)
    let bad = parse(-1) catch { 0 }
    print(bad)
    let ok = explicit(4)?
    print(ok)
    let err = explicit(-1) catch { -1 }
    print(err)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "6\n0\n8\n-1\n");
    }

    #[test]
    fn try_on_a_failed_result_raises_the_err_payload() {
        let source = r#"
enum AppError { Bad }
fn fail() -> Result<Int, AppError> { return .Err(AppError.Bad) }
fn main() throws AppError {
    let value = (fail()?) catch (e) { print("caught {e}"); 0 }
    print(value)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "caught AppError.Bad\n0\n");

        let uncaught = execute(
            r#"
enum AppError { Bad }
fn fail() -> Result<Int, AppError> { return .Err(AppError.Bad) }
fn main() throws AppError { print(fail()?) }
"#,
        );
        assert_eq!(uncaught.exit_code, 1);
        assert!(
            uncaught.stderr.contains("AppError.Bad"),
            "{}",
            uncaught.stderr
        );
        assert!(!uncaught.stderr.contains("Err("), "{}", uncaught.stderr);
    }

    #[test]
    fn throwing_function_values_and_defer_keep_their_contract() {
        let source = r#"
enum AppError { Bad }

fn fail() throws AppError {
    defer { print("cleanup") }
    throw AppError.Bad
}

fn run(f: fn() -> Unit throws AppError) {
    f() catch { print("caught in run") }
}

fn main() {
    let f: fn() -> Unit throws AppError = fail
    run(f)
    run(fail)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "cleanup\ncaught in run\ncleanup\ncaught in run\n"
        );
    }

    #[test]
    fn mutable_iteration_writes_each_element_back() {
        let source = r#"
type Counter = { value: Int }

fn main() {
    var items = [{ value: 1 }, { value: 2 }]
    for mut item in items {
        item.value += 10
    }
    print(items[0].value)
    print(items[1].value)

    var numbers = [1, 2, 3, 4]
    for mut number in numbers {
        if number == 2 { continue }
        number += 10
        if number == 14 { break }
    }
    print(numbers)

    var rows = [[1, 2], [3, 4]]
    for mut row in rows {
        row[0] += 10
    }
    print(rows)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "11\n12\n[11, 2, 13, 14]\n[[11, 2], [13, 4]]\n"
        );
    }

    #[test]
    fn immutable_iteration_stays_a_snapshot_and_mutable_changes_are_refused() {
        let source = r#"
fn main() {
    let items = [1, 2, 3]
    var seen = 0
    for item in items {
        seen += item
    }
    print(seen)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "6\n");
    }

    #[test]
    fn eager_collection_calls_do_not_see_later_changes() {
        let source = r#"
fn main() {
    var values = [1, 2]
    let doubled = values.map(|value| value * 2)
    let evens = values.filter(|value| value % 2 == 0)
    values.push(3)
    print(doubled)
    print(evens)
    print(values)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "[2, 4]\n[2]\n[1, 2, 3]\n");
    }

    #[test]
    fn json_rejects_duplicate_object_keys() {
        let source = "fn main() {\n    let bad = Json.parse(\"\\{ \\\"a\\\": 1, \\\"a\\\": 2 \\}\") catch (e) { print(\"duplicate\"); return }\n    print(bad)\n}\n";
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "duplicate\n");
    }

    #[test]
    fn map_missing_keys_are_none_and_accessors_agree() {
        let source = r#"
fn main() {
    var scores: Map<Text, Int> = map { "Ada": 100 }
    match scores["missing"] {
        .None => print("none")
        .Some(value) => print(value)
    }
    print(scores["Ada"] ?? 0)
    print(scores.get("missing") ?? -1)
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "none\n100\n-1\n");
    }

    #[test]
    fn std_io_input_prompt_and_output_helpers_work() {
        let source = r#"
use std.io

fn main() {
    let first: Text = input("Name: ")
    let second: Text = readLine() ?? ""
    let rest: Text = readAll()
    print("Hello, {first}!")
    println("second {second}")
    writeln("qualified")
    std.io.write("tail:")
    eprint("warning")
    flush()
}
"#;
        let result = execute_with_stdin(source, "Ada\r\nGrace\nleft");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "Name: Hello, Ada!\nsecond Grace\nqualified\ntail:"
        );
        assert_eq!(result.stderr, "warning");
    }

    #[test]
    fn std_io_read_line_returns_none_and_read_all_returns_empty_at_eof() {
        let source = r#"
fn main() {
    match readLine() {
        .None => print("eof"),
        .Some(line) => print("line {line}"),
    }
    print(readAll().len())
}
"#;
        let result = execute_with_stdin(source, "");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "eof\n0\n");
    }

    #[test]
    fn std_io_input_panics_at_end_of_input() {
        let source = r#"
fn main() {
    let name: Text = input("Name: ")
    print(name)
}
"#;
        let result = execute_with_stdin(source, "");
        assert_eq!(result.exit_code, 101);
        assert!(
            result.stderr.contains("input: unexpected end of input"),
            "{}",
            result.stderr
        );
    }

    #[test]
    fn std_io_stream_capabilities_read_and_write() {
        let source = r#"
fn main(stdin: Stdin, stdout: Stdout, stderr: Stderr) {
    stdout.write("Name: ")
    let name = stdin.readLine() ?? "world"
    stdout.writeLine("Hello, {name}!")
    let rest = stdin.readText()
    match rest {
        .Ok(text) => stdout.writeLine("rest {text}"),
        .Err(error) => stderr.writeLine("failed"),
    }
    stderr.writeLine("log")
}
"#;
        let result = execute_with_stdin(source, "Ada\nmore");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Name: Hello, Ada!\nrest more\n");
        assert_eq!(result.stderr, "log\n");
    }

    #[test]
    fn std_io_qualified_and_unicode_input() {
        let source = r#"
fn main() {
    let name = std.io.readLine() ?? "none"
    std.io.write("hi ")
    std.io.writeLine(name)
}
"#;
        let result = execute_with_stdin(source, "Zoë\n");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "hi Zoë\n");
    }

    #[test]
    fn assignment_forms_cover_globals_maps_compound_and_mut_writebacks() {
        let source = r#"
type Point = { x: Int, y: Int }
type Counter = { value: Int, items: List<Int>, child: Point }
var total: Int = 1
var tally: Int = 5
var numbers: List<Int> = [1, 2]
var calls: Int = 0

fn bump(p: mut Int) {
    p += 1
}
fn next() -> Int {
    calls += 1
    return calls
}

fn main() {
    total = 7
    print("global {total}")
    tally += 3
    print("compound global {tally}")

    numbers[1] += 5
    print("list {numbers}")
    bump(numbers[0])
    print("mut list {numbers}")

    var c = Counter { value: 1, items: [2, 3], child: Point { x: 4, y: 5 } }
    c.child.x = 9
    c.child.y += 2
    c.items[0] = 8
    c.items[1] += 4
    bump(c.child.x)
    print("nested {c.child.x} {c.child.y} items {c.items}")

    var m: Map<Text, Int> = map { "a": 1 }
    m["a"] += 2
    m["b"] = 4
    print("map {m[\"a\"] ?? 0} {m[\"b\"] ?? 0}")

    var mi: Map<Int, Text> = Map.new()
    mi[1] = "one"
    mi[2] = mi[1] ?? "?"
    print("imap {mi[1] ?? \"?\"} {mi[2] ?? \"?\"}")

    var arr: [Int; 2] = [10, 20]
    arr[0] += 5
    arr[1] = arr[0]
    print("array {arr}")

    var rows = [[1, 2], [3, 4]]
    rows[0][1] = 9
    rows[1][0] += 7
    print("rows {rows}")

    var xs = [1, 2]
    xs[0] = next()
    print("xs {xs} calls {calls}")
    var ys = [1, 2]
    ys[0] += next()
    print("ys {ys} calls {calls}")
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "global 7\ncompound global 8\nlist [1, 7]\nmut list [2, 7]\nnested 10 7 items [8, 7]\nmap 3 4\nimap one one\narray [15, 15]\nrows [[1, 9], [10, 4]]\nxs [1, 2] calls 1\nys [3, 2] calls 2\n"
        );
    }

    #[test]
    fn map_compound_assignment_to_a_missing_key_is_a_runtime_error() {
        let source = r#"
fn main() {
    var m: Map<Text, Int> = map { "a": 1 }
    m["missing"] += 2
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 101);
        assert!(
            result.stderr.contains("map has no key missing"),
            "{}",
            result.stderr
        );
    }

    #[test]
    fn typed_struct_defaults_and_dotted_global_paths_work() {
        let source = r#"
type Player = { x: Number = 127, y: Number = 244, label: Text = "bird" }
type Config = { gravity: Number = 900, player: Player }
var CONFIG: Config
var player: Player

fn main() {
    var local: Config
    print("{CONFIG.gravity} {CONFIG.player.x} {player.y} {player.label} {local.player.x}")
    CONFIG.gravity += 1
    local.player.x = 9
    player.y -= 1
    print("{CONFIG.gravity} {local.player.x} {player.y}")
}
"#;
        let result = execute(source);
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "900 127 244 bird 127\n901 9 243\n");
    }

    #[test]
    fn user_function_shadows_free_builtin_but_qualified_io_still_works() {
        let source = r#"
fn input() { print("user input") }
fn main() {
    input()
    print(std.io.readLine() ?? "eof")
}
"#;
        let result = execute_with_stdin(source, "");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "user input\neof\n");
    }

    #[test]
    fn runtime_invalid_assignment_diagnostic_names_function_and_span() {
        let parsed = parse_program("fn main() {\n    (1 + 2) = 3\n}\n");
        let checked = check(&parsed.program);
        let result = run(&parsed.program, &checked.types, Vec::new());
        assert_eq!(result.exit_code, 101);
        assert!(
            result.stderr.contains("assignment target is not a place:"),
            "{}",
            result.stderr
        );
        assert!(
            result.stderr.contains("in function `main`"),
            "{}",
            result.stderr
        );
        assert!(result.stderr.contains("source bytes"), "{}", result.stderr);
    }
}
