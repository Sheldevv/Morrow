//! `morrow` — the Morrow command-line tool.
//!
//! Commands that are not implemented say so and exit with status 2. They never
//! pretend to succeed.

use std::path::Path;
use std::process::ExitCode;

use morrow_cli::{
    analyze, execute, execute_tests, project_template, read_source, resolve_main_path,
    HELLO_TEMPLATE,
};
use morrow_syntax::{Expr, ExprKind, ItemKind, StmtKind};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first().map(String::as_str) else {
        print_help();
        return ExitCode::from(2);
    };
    match command {
        "help" | "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        "version" | "--version" | "-V" => {
            println!("morrow {VERSION}");
            ExitCode::SUCCESS
        }
        "new" => command_new(arguments.get(1).map(String::as_str)),
        "init" => command_init(),
        "run" => command_run(&arguments[1..]),
        "check" => command_check(&arguments[1..]),
        "test" => command_test(&arguments[1..]),
        "clean" => {
            println!("nothing to clean: this version has no build cache");
            ExitCode::SUCCESS
        }
        "doc" => command_doc(&arguments[1..]),
        "audit" => command_audit(&arguments[1..]),
        "fmt" | "lint" | "repl" | "add" | "remove" | "update" => {
            eprintln!(
                "morrow {command}: not implemented yet. This version implements new, init, run, check, test, doc, audit and clean."
            );
            ExitCode::from(2)
        }
        other => {
            eprintln!("morrow: unknown command `{other}`");
            print_help();
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "morrow {VERSION}\n\
         One language. One semantics. Three levels of proof.\n\n\
         Usage: morrow <command> [options]\n\n\
         Commands:\n\
           new NAME        create a project in ./NAME\n\
           init            create a project in the current directory\n\
           run [FILE]      check and execute (default: src/main.morrow)\n\
           check [FILE]    parse and type-check only\n\
           test [FILE]     run every @test function\n\
           doc [FILE]      list public declarations\n\
           audit [FILE]    report capabilities and unsafe blocks\n\
           clean           remove build output (none yet)\n\
           version         print the version\n\
         Not implemented yet: fmt, lint, repl, add, remove, update.\n\n\
         Exit codes: 0 success, 1 compile/runtime failure, 2 usage error."
    );
}

fn command_new(name: Option<&str>) -> ExitCode {
    let Some(name) = name else {
        eprintln!("morrow new: need a project name");
        return ExitCode::from(2);
    };
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        eprintln!("morrow new: `{name}` is not a valid project name");
        return ExitCode::from(2);
    }
    let directory = Path::new(name);
    if directory.exists() {
        eprintln!("morrow new: `{name}` already exists");
        return ExitCode::from(1);
    }
    if let Err(error) = create_project(directory, name) {
        eprintln!("morrow new: {error}");
        return ExitCode::from(1);
    }
    println!("created `{name}`");
    println!("next: cd {name} && morrow run");
    ExitCode::SUCCESS
}

fn command_init() -> ExitCode {
    let directory = Path::new(".");
    let name = std::env::current_dir()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "app".to_string());
    if Path::new("morrow.toml").exists() {
        eprintln!("morrow init: `morrow.toml` already exists here");
        return ExitCode::from(1);
    }
    if let Err(error) = create_project(directory, &name) {
        eprintln!("morrow init: {error}");
        return ExitCode::from(1);
    }
    println!("initialised `{name}`");
    ExitCode::SUCCESS
}

fn create_project(directory: &Path, name: &str) -> Result<(), String> {
    std::fs::create_dir_all(directory.join("src")).map_err(|e| e.to_string())?;
    std::fs::write(directory.join("morrow.toml"), project_template(name))
        .map_err(|e| e.to_string())?;
    std::fs::write(directory.join("src/main.morrow"), HELLO_TEMPLATE).map_err(|e| e.to_string())?;
    Ok(())
}

fn command_run(arguments: &[String]) -> ExitCode {
    let mut path: Option<&str> = None;
    let mut program_args = Vec::new();
    let mut after_separator = false;
    for argument in arguments {
        if after_separator {
            program_args.push(argument.clone());
        } else if argument == "--" {
            after_separator = true;
        } else if path.is_none() {
            path = Some(argument.as_str());
        } else {
            eprintln!("morrow run: unexpected argument `{argument}`");
            return ExitCode::from(2);
        }
    }
    let path = match resolve_main_path(path) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow run: {error}");
            return ExitCode::from(2);
        }
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow run: {error}");
            return ExitCode::from(2);
        }
    };
    let analysis = analyze(&source);
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    if !analysis.diagnostics.is_empty() {
        eprint!("{}", analysis.render(&path, &source));
    }
    let result = execute(&analysis.program, &analysis.types, program_args);
    print!("{}", result.stdout);
    eprint!("{}", result.stderr);
    ExitCode::from(result.exit_code.clamp(0, 255) as u8)
}

fn command_check(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow check: {error}");
            return ExitCode::from(2);
        }
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow check: {error}");
            return ExitCode::from(2);
        }
    };
    let analysis = analyze(&source);
    if !analysis.diagnostics.is_empty() {
        eprint!("{}", analysis.render(&path, &source));
    }
    if analysis.has_errors() {
        ExitCode::from(1)
    } else {
        println!("{path}: ok");
        ExitCode::SUCCESS
    }
}

fn command_test(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow test: {error}");
            return ExitCode::from(2);
        }
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow test: {error}");
            return ExitCode::from(2);
        }
    };
    let analysis = analyze(&source);
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    let outcomes = execute_tests(&analysis.program, &analysis.types);
    if outcomes.is_empty() {
        eprintln!("morrow test: no `@test` functions in {path}");
        return ExitCode::from(1);
    }
    println!("running {} test(s)", outcomes.len());
    let mut failed = 0;
    for outcome in &outcomes {
        if outcome.passed {
            println!("test {} ... ok", outcome.name);
            if !outcome.stdout.is_empty() {
                print!("{}", outcome.stdout);
            }
        } else {
            failed += 1;
            println!("test {} ... FAILED", outcome.name);
            if let Some(message) = &outcome.message {
                println!("  {message}");
            }
        }
    }
    if failed == 0 {
        println!("{} passed", outcomes.len());
        ExitCode::SUCCESS
    } else {
        println!("{failed} failed, {} passed", outcomes.len() - failed);
        ExitCode::from(1)
    }
}

fn command_doc(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow doc: {error}");
            return ExitCode::from(2);
        }
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow doc: {error}");
            return ExitCode::from(2);
        }
    };
    let analysis = analyze(&source);
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    println!("# {}", path);
    for item in &analysis.program.items {
        if item.visibility == morrow_syntax::Visibility::Private {
            continue;
        }
        match &item.kind {
            ItemKind::Function(function) => println!(
                "fn {}({} param(s)){}",
                function.name,
                function.params.len(),
                function.ret.as_ref().map(|_| " -> ...").unwrap_or("")
            ),
            ItemKind::Struct(decl) => println!("type {}", decl.name),
            ItemKind::Enum(decl) => println!("enum {}", decl.name),
            ItemKind::Constant(constant) => println!("const {}", constant.name),
            _ => {}
        }
    }
    ExitCode::SUCCESS
}

fn command_audit(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow audit: {error}");
            return ExitCode::from(2);
        }
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow audit: {error}");
            return ExitCode::from(2);
        }
    };
    let analysis = analyze(&source);
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    let mut capabilities = Vec::new();
    let mut unsafe_blocks = 0;
    for item in &analysis.program.items {
        if let ItemKind::Function(function) = &item.kind {
            if function.name == "main" {
                for param in &function.params {
                    if let morrow_syntax::TypeKind::Path { path, .. } = &param.ty.kind {
                        if let Some(name) = path.last() {
                            capabilities.push(name.clone());
                        }
                    }
                }
            }
            if let morrow_syntax::FnBody::Block(block) = &function.body {
                unsafe_blocks += count_unsafe_block(block);
            }
        }
    }
    println!("audit: {path}");
    println!(
        "capabilities: {}",
        if capabilities.is_empty() {
            "none".to_string()
        } else {
            capabilities.join(", ")
        }
    );
    println!("unsafe blocks: {unsafe_blocks}");
    ExitCode::SUCCESS
}

fn count_unsafe_block(block: &morrow_syntax::Block) -> usize {
    let mut count = 0;
    for statement in &block.statements {
        match &statement.kind {
            StmtKind::Expr(Expr {
                kind: ExprKind::Unsafe(inner),
                ..
            }) => count += 1 + count_unsafe_block(inner),
            StmtKind::Expr(expr) => count += count_unsafe_expr(expr),
            StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } => {
                count += count_unsafe_expr(value)
            }
            StmtKind::Var { value, .. } => {
                if let Some(value) = value {
                    count += count_unsafe_expr(value);
                }
            }
            StmtKind::Defer(inner)
            | StmtKind::Region { block: inner, .. }
            | StmtKind::Scope { block: inner } => count += count_unsafe_block(inner),
            _ => {}
        }
    }
    if let Some(tail) = &block.tail {
        count += count_unsafe_expr(tail);
    }
    count
}

fn count_unsafe_expr(expr: &Expr) -> usize {
    match &expr.kind {
        ExprKind::Unsafe(block) => 1 + count_unsafe_block(block),
        ExprKind::Block(block) => count_unsafe_block(block),
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            count_unsafe_expr(cond)
                + count_unsafe_block(then_block)
                + else_branch.as_deref().map(count_unsafe_expr).unwrap_or(0)
        }
        ExprKind::Call { callee, args } => {
            count_unsafe_expr(callee)
                + args
                    .iter()
                    .map(|a| count_unsafe_expr(&a.value))
                    .sum::<usize>()
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            count_unsafe_expr(receiver)
                + args
                    .iter()
                    .map(|a| count_unsafe_expr(&a.value))
                    .sum::<usize>()
        }
        ExprKind::Binary { left, right, .. } => count_unsafe_expr(left) + count_unsafe_expr(right),
        _ => 0,
    }
}
