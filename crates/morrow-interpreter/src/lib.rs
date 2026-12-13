//! Tree-walking reference interpreter.
//!
//! The interpreter executes the checked AST directly. It is the semantic
//! reference for future backends: values have copy semantics, `mut` parameters
//! write back to the caller's place, errors are `Result` values, and a failing
//! `main` exits with status 1.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use morrow_diagnostics::Span;
use morrow_semantics::Ty;
use morrow_syntax::*;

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

#[derive(Debug)]
struct ClosureValue {
    params: Vec<String>,
    body: Expr,
    captured: Vec<(String, Value)>,
}

#[derive(Clone, Debug)]
enum Accessor {
    Field(String),
    Index(usize),
}

#[derive(Clone, Debug)]
enum Signal {
    Panic(String),
    Error(Value),
    Return(Value),
    Break(Option<String>),
    Continue(Option<String>),
}

type Eval = Result<Value, Signal>;

#[derive(Default)]
struct Frame {
    vars: HashMap<String, Value>,
    defers: Vec<Block>,
}

struct Interpreter<'a> {
    functions: HashMap<String, FnDecl>,
    methods: HashMap<(String, String), FnDecl>,
    structs: HashMap<String, StructDecl>,
    enums: HashMap<String, EnumDecl>,
    consts: HashMap<String, Expr>,
    types: &'a HashMap<usize, Ty>,
    scopes: Vec<Frame>,
    stdout: String,
    stderr: String,
    args: Vec<String>,
    steps: u64,
    depth: usize,
}

const STEP_LIMIT: u64 = 50_000_000;
const DEPTH_LIMIT: usize = 512;

/// Run a checked program. The caller must have run `morrow_semantics::check`
/// and must not call this function when there are errors.
pub fn run(program: &Program, types: &HashMap<usize, Ty>, args: Vec<String>) -> RunResult {
    let mut interpreter = Interpreter::new(program, types, args);
    interpreter.run_main()
}

/// Run every function marked `@test`. Each test gets a fresh interpreter, so
/// output and state cannot leak from one test into the next.
pub fn run_tests(program: &Program, types: &HashMap<usize, Ty>) -> Vec<TestOutcome> {
    let mut outcomes = Vec::new();
    for item in &program.items {
        if !item.attributes.iter().any(|attribute| attribute.is("test")) {
            continue;
        }
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        let mut interpreter = Interpreter::new(program, types, Vec::new());
        let write_backs = vec![None; function.params.len()];
        let result = interpreter.call_decl(function, Vec::new(), write_backs);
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

impl<'a> Interpreter<'a> {
    fn new(program: &'a Program, types: &'a HashMap<usize, Ty>, args: Vec<String>) -> Self {
        let mut functions = HashMap::new();
        let mut methods = HashMap::new();
        let mut structs = HashMap::new();
        let mut enums = HashMap::new();
        let mut consts = HashMap::new();
        for item in &program.items {
            match &item.kind {
                ItemKind::Function(function) => {
                    functions.insert(function.name.clone(), function.clone());
                }
                ItemKind::Struct(decl) => {
                    structs.insert(decl.name.clone(), decl.clone());
                }
                ItemKind::Enum(decl) => {
                    enums.insert(decl.name.clone(), decl.clone());
                }
                ItemKind::Constant(constant) => {
                    consts.insert(constant.name.clone(), constant.value.clone());
                }
                ItemKind::Extend(decl) => {
                    let target = match &decl.target.kind {
                        TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
                        _ => continue,
                    };
                    for method in &decl.methods {
                        methods.insert((target.clone(), method.name.clone()), method.clone());
                    }
                }
                _ => {}
            }
        }
        Interpreter {
            functions,
            methods,
            structs,
            enums,
            consts,
            types,
            scopes: Vec::new(),
            stdout: String::new(),
            stderr: String::new(),
            args,
            steps: 0,
            depth: 0,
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
            match self.eval_expr(&expr) {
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
                "Fs" | "Args" | "Clock" | "Rng" | "Net" | "Dyn" | "Gpu" | "Process" => {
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
        match self.call_decl(&main, values, write_backs) {
            Ok(_) => RunResult {
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
                exit_code: 0,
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

    fn signal_message(&self, signal: &Signal) -> String {
        match signal {
            Signal::Error(value) => display_value(value),
            Signal::Panic(message) => message.clone(),
            Signal::Return(_) => "unexpected return at top level".into(),
            Signal::Break(_) => "unexpected break at top level".into(),
            Signal::Continue(_) => "unexpected continue at top level".into(),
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
    }

    fn set_var(&mut self, name: &str, value: Value) {
        for frame in self.scopes.iter_mut().rev() {
            if frame.vars.contains_key(name) {
                frame.vars.insert(name.to_string(), value);
                return;
            }
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    fn eval_expr(&mut self, expr: &Expr) -> Eval {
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
                Ok(Value::Array(values))
            }
            ExprKind::Path(segments) => self.eval_path(segments),
            ExprKind::Variant { name, args } => {
                let values = args
                    .iter()
                    .map(|arg| self.eval_expr(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let type_name = match self.types.get(&expr.span.start) {
                    Some(Ty::Named(name)) => name.clone(),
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
                let base_value = self.eval_expr(base)?;
                self.read_field(&base_value, name, expr)
            }
            ExprKind::Index { base, index } => {
                let base_value = self.eval_expr(base)?;
                let index_value = self.eval_expr(index)?;
                let index = match index_value {
                    Value::Int(value) => value,
                    other => {
                        return Err(Signal::Panic(format!(
                            "index must be Int, found {}",
                            display_value(&other)
                        )))
                    }
                };
                match base_value {
                    Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                        if index < 0 || index as usize >= items.len() {
                            return Err(Signal::Panic(format!(
                                "index {index} is out of bounds for length {}",
                                items.len()
                            )));
                        }
                        Ok(items[index as usize].clone())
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
                args,
            } => self.eval_method_call(receiver, name, args, expr),
            ExprKind::StructLit { path, fields } => self.eval_struct_literal(path, fields),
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
                pattern,
                iter,
                body,
            } => {
                let iterable = self.eval_expr(iter)?;
                let items = self.iter_values(iterable)?;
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
                            Err(Signal::Error(value))
                        }
                    }
                    other => Err(Signal::Panic(format!(
                        "`?` needs a Result, found {}",
                        display_value(other)
                    ))),
                }
            }
            ExprKind::Catch {
                expr: inner,
                binding,
                block,
            } => match self.eval_expr(inner) {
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
                self.eval_cast(value, ty)
            }
            ExprKind::Unsafe(block) => self.eval_block(block),
        }
    }

    fn eval_path(&mut self, segments: &[String]) -> Eval {
        if segments.len() == 1 {
            let name = &segments[0];
            if let Some(value) = self.lookup(name) {
                return Ok(value);
            }
            if self.consts.contains_key(name) {
                let expr = self.consts.get(name).cloned().unwrap();
                return self.eval_expr(&expr);
            }
            if self.functions.contains_key(name) {
                return Ok(Value::Function(name.clone()));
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
        let values = args
            .iter()
            .map(|arg| self.eval_expr(&arg.value))
            .collect::<Result<Vec<_>, _>>()?;
        if let ExprKind::Path(segments) = &callee.kind {
            if segments.len() == 1 {
                let name = &segments[0];
                match name.as_str() {
                    "print" => {
                        let text = values.first().map(display_value).unwrap_or_default();
                        self.stdout.push_str(&text);
                        self.stdout.push('\n');
                        return Ok(Value::Unit);
                    }
                    "eprintln" => {
                        let text = values.first().map(display_value).unwrap_or_default();
                        self.stderr.push_str(&text);
                        self.stderr.push('\n');
                        return Ok(Value::Unit);
                    }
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
                if let Some(function) = self.functions.get(name).cloned() {
                    let (values, write_backs) =
                        self.prepare_call(&function.params, args, values)?;
                    return self.call_decl(&function, values, write_backs);
                }
                if let Some(decl) = self.structs.get(name).cloned() {
                    return self.construct_struct(&decl, values);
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
                let write_backs = vec![None; function.params.len()];
                self.call_decl(&function, values, write_backs)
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

    fn eval_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], expr: &Expr) -> Eval {
        let mut receiver_value = self.eval_expr(receiver)?;
        let values = args
            .iter()
            .map(|arg| self.eval_expr(&arg.value))
            .collect::<Result<Vec<_>, _>>()?;
        let place = self.resolve_place(receiver);
        if let Some(result) =
            self.eval_builtin_method(&mut receiver_value, name, values.clone(), expr)
        {
            if let Some((root, accessors)) = place.clone() {
                self.assign_root(&root, &accessors, receiver_value)?;
            }
            return result;
        }
        let type_name = value_type_name(&receiver_value);
        if let Some(method) = self.methods.get(&(type_name, name.to_string())).cloned() {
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
            return self.call_decl(&method, call_values, write_backs);
        }
        Err(Signal::Panic(format!(
            "no method `{name}` for {}",
            display_value(&receiver_value)
        )))
    }

    fn eval_builtin_method(
        &mut self,
        receiver: &mut Value,
        name: &str,
        args: Vec<Value>,
        _expr: &Expr,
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
            (Value::List(items), "push") => {
                if let Some(value) = args.first() {
                    items.push(value.clone());
                    Some(Ok(Value::Unit))
                } else {
                    Some(Err(Signal::Panic("push needs a value".into())))
                }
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
            (Value::List(items), "contains") => {
                let needle = args.first().cloned().unwrap_or(Value::Unit);
                Some(Ok(Value::Bool(
                    items.iter().any(|item| values_equal(item, &needle)),
                )))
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
            (Value::List(items), "reverse") => {
                items.reverse();
                Some(Ok(Value::Unit))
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
            (Value::Map(entries), "len") => Some(Ok(Value::Int(entries.len() as i64))),
            (Value::Map(entries), "isEmpty") => Some(Ok(Value::Bool(entries.is_empty()))),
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
            (Value::Capability(capability), "readText") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                Some(Ok(match std::fs::read_to_string(&path) {
                    Ok(text) => ok_value(Value::Text(text)),
                    Err(error) => err_value(io_error(&error)),
                }))
            }
            (Value::Capability(capability), "writeText") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                let text = args.get(1).map(display_value).unwrap_or_default();
                Some(Ok(match std::fs::write(&path, text) {
                    Ok(()) => ok_value(Value::Unit),
                    Err(error) => err_value(io_error(&error)),
                }))
            }
            (Value::Capability(capability), "exists") if capability == "Fs" => {
                let path = args.first().map(display_value).unwrap_or_default();
                Some(Ok(Value::Bool(std::path::Path::new(&path).exists())))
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
                let millis = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as i64)
                    .unwrap_or(0);
                Some(Ok(Value::Int(millis)))
            }
            (_, "clone") => Some(Ok(original_receiver)),
            _ => None,
        }
    }

    fn eval_struct_literal(&mut self, path: &[String], fields: &[(String, Expr)]) -> Eval {
        if path.len() == 1 {
            let type_name = &path[0];
            let Some(decl) = self.structs.get(type_name).cloned() else {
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
            return Ok(Value::Struct {
                type_name: type_name.clone(),
                fields: values,
            });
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

    fn construct_struct(&mut self, decl: &StructDecl, values: Vec<Value>) -> Eval {
        match &decl.kind {
            StructKind::Distinct(_) => Ok(Value::Struct {
                type_name: decl.name.clone(),
                fields: vec![(
                    "value".into(),
                    values.first().cloned().unwrap_or(Value::Unit),
                )],
            }),
            _ => {
                let fields = decl
                    .fields
                    .iter()
                    .zip(values.into_iter())
                    .map(|(field, value)| (field.name.clone(), value))
                    .collect();
                Ok(Value::Struct {
                    type_name: decl.name.clone(),
                    fields,
                })
            }
        }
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
        match base {
            Value::Struct { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| {
                    Signal::Panic(format!("no field `{name}` on {}", display_value(base)))
                }),
            Value::Enum { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| {
                    Signal::Panic(format!(
                        "no field `{name}` on enum value at {}",
                        expr.span.start
                    ))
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

    fn eval_cast(&mut self, value: Value, ty: &TypeExpr) -> Eval {
        let target = match &ty.kind {
            TypeKind::Path { path, .. } => path.last().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        match (value, target.as_str()) {
            (Value::Int(value), "Int") => Ok(Value::Int(value)),
            (Value::Int(value), "Float") => Ok(Value::Float(value as f64)),
            (Value::Float(value), "Float") => Ok(Value::Float(value)),
            (Value::Float(value), "Int") => Ok(Value::Int(value as i64)),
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
            Value::List(items) | Value::Array(items) | Value::Tuple(items) => Ok(items),
            Value::Text(text) => Ok(text.chars().map(Value::Char).collect()),
            Value::Map(entries) => Ok(entries
                .into_iter()
                .map(|(key, value)| Value::Tuple(vec![key, value]))
                .collect()),
            other => Err(Signal::Panic(format!(
                "{} cannot be iterated",
                display_value(&other)
            ))),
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
                    None => default_value(ty.as_ref()),
                };
                self.declare(name, value);
                Ok(())
            }
            StmtKind::Assign { place, op, value } => {
                let new_value = self.eval_expr(value)?;
                if *op == AssignOp::Assign {
                    let (root, accessors) = self
                        .resolve_place(place)
                        .ok_or_else(|| Signal::Panic("assignment target is not a place".into()))?;
                    self.assign_root(&root, &accessors, new_value)?;
                } else {
                    let current = self.eval_place(place)?;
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
                    let (root, accessors) = self
                        .resolve_place(place)
                        .ok_or_else(|| Signal::Panic("assignment target is not a place".into()))?;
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

    fn eval_place(&mut self, place: &Expr) -> Eval {
        self.eval_expr(place)
    }

    fn resolve_place(&mut self, place: &Expr) -> Option<(String, Vec<Accessor>)> {
        match &place.kind {
            ExprKind::Path(segments) if segments.len() == 1 => {
                if self.lookup(&segments[0]).is_some() {
                    Some((segments[0].clone(), Vec::new()))
                } else {
                    None
                }
            }
            ExprKind::Field { base, name } => {
                let (root, mut accessors) = self.resolve_place(base)?;
                accessors.push(Accessor::Field(name.clone()));
                Some((root, accessors))
            }
            ExprKind::Index { base, index } => {
                let (root, mut accessors) = self.resolve_place(base)?;
                let index_value = self.eval_expr(index).ok()?;
                let Value::Int(index) = index_value else {
                    return None;
                };
                if index < 0 {
                    return None;
                }
                accessors.push(Accessor::Index(index as usize));
                Some((root, accessors))
            }
            _ => None,
        }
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
        let mut assigned: Vec<Option<usize>> = vec![None; params.len()];
        let mut next_positional = 0usize;
        for (arg_index, arg) in args.iter().enumerate() {
            let index = if let Some(name) = &arg.name {
                params.iter().position(|param| param.name == *name)
            } else {
                while next_positional < params.len() && assigned[next_positional].is_some() {
                    next_positional += 1;
                }
                let index = (next_positional < params.len()).then_some(next_positional);
                next_positional += 1;
                index
            };
            if let Some(index) = index {
                if assigned[index].is_none() {
                    assigned[index] = Some(arg_index);
                }
            }
        }
        let mut ordered = Vec::with_capacity(params.len());
        let mut write_backs = Vec::with_capacity(params.len());
        for (index, param) in params.iter().enumerate() {
            if let Some(arg_index) = assigned[index] {
                ordered.push(values.get(arg_index).cloned().unwrap_or(Value::Unit));
                write_backs.push(if param.mode == ParamMode::Write {
                    self.resolve_place(&args[arg_index].value)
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
        let mut result = match &function.body {
            FnBody::Block(block) => self.eval_block(block),
            FnBody::Expr(expr) => self.eval_expr(expr),
        };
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
                let expected_variant = if variant.is_empty() {
                    path.as_ref().and_then(|path| path.last().cloned())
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

fn set_accessor(value: &mut Value, accessors: &[Accessor], new_value: Value) -> Result<(), Signal> {
    let Some((first, rest)) = accessors.split_first() else {
        *value = new_value;
        return Ok(());
    };
    match first {
        Accessor::Field(name) => match value {
            Value::Struct { fields, .. } | Value::Enum { fields, .. } => {
                let slot = fields
                    .iter_mut()
                    .find(|(field, _)| field == name)
                    .ok_or_else(|| Signal::Panic(format!("no field `{name}`")))?;
                set_accessor(&mut slot.1, rest, new_value)
            }
            _ => Err(Signal::Panic("field access on a non-struct value".into())),
        },
        Accessor::Index(index) => match value {
            Value::List(items) | Value::Array(items) | Value::Tuple(items) => {
                let slot = items
                    .get_mut(*index)
                    .ok_or_else(|| Signal::Panic("index out of bounds".into()))?;
                set_accessor(slot, rest, new_value)
            }
            _ => Err(Signal::Panic("index access on a non-list value".into())),
        },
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
        Value::Tuple(_) => "Tuple".into(),
        Value::Array(_) => "Array".into(),
        Value::Range { .. } => "Range".into(),
        Value::Struct { type_name, .. } => type_name.clone(),
        Value::Enum { type_name, .. } => type_name.clone(),
        Value::Function(_) => "Fn".into(),
        Value::Closure(_) => "Fn".into(),
        Value::Capability(name) => name.clone(),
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

fn default_value(ty: Option<&TypeExpr>) -> Value {
    let Some(ty) = ty else {
        return Value::Unit;
    };
    match &ty.kind {
        TypeKind::Path { path, args } => {
            let name = path.last().cloned().unwrap_or_default();
            match name.as_str() {
                "Int" => Value::Int(0),
                "Float" => Value::Float(0.0),
                "Bool" => Value::Bool(false),
                "Text" => Value::Text(String::new()),
                "Char" => Value::Char('\0'),
                "List" => {
                    let _ = args;
                    Value::List(Vec::new())
                }
                "Map" => Value::Map(Vec::new()),
                "Option" => none_value(),
                _ => Value::Unit,
            }
        }
        TypeKind::Array(inner, length) => Value::Array(vec![default_value(Some(inner)); *length]),
        TypeKind::Tuple(items) => {
            Value::Tuple(items.iter().map(|ty| default_value(Some(ty))).collect())
        }
        _ => Value::Unit,
    }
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
