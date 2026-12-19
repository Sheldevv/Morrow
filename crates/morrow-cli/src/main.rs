//! `morrow` — the Morrow command-line tool.
//!
//! One driver for four execution models: interpret source, build a native
//! executable, build a portable bytecode image for the VM, or fuse the VM and
//! the image into one distributable file.
//!
//! Commands that are not implemented say so and exit with status 2. They never
//! pretend to succeed.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use morrow_cli::{
    analyze_with_check_config, bytecode_image_with_modules, collect_assets, collect_native_assets,
    current_executable_has_fused_footer, current_fused_payload, execute_tests_with_modules,
    execute_with_modules, fuse_current_executable, fuse_runtime_executable,
    fuse_runtime_executable_vm, fused_host_marked, human_size, project_template_for, read_source,
    resolve_main_path, runtime, write_executable, Analysis, RelatedFileDiagnostics, HELLO_TEMPLATE,
    LIBRARY_TEMPLATE,
};
use morrow_semantics::CheckConfig;
mod ecosystem;
mod modules;
mod pkg;
mod plugins;
mod registry;
mod toolchain;

use morrow_diagnostics::render_all;
use morrow_package::PackageReader;
use morrow_syntax::{Expr, ExprKind, ItemKind, StmtKind};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    // Rust ignores SIGPIPE, so a normal `morrow ... | head` would panic on
    // the first closed stdout. Restore the Unix default: the reader closes the
    // pipe and the process ends quietly.
    #[cfg(unix)]
    unsafe {
        unsafe extern "C" {
            fn signal(signal: i32, handler: usize) -> usize;
        }
        const SIGPIPE: i32 = 13;
        const SIG_DFL: usize = 0;
        let _ = signal(SIGPIPE, SIG_DFL);
    }

    // A fused executable is this same binary with a payload appended. Detect it
    // before command dispatch so a distributed program needs no arguments.
    if let Some(payload) = current_fused_payload() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        return run_image(&payload, args);
    }
    if current_executable_has_fused_footer() {
        eprintln!(
            "morrow: this fused executable is corrupt: its payload does not match the footer"
        );
        return ExitCode::from(1);
    }
    // A prepared host with no payload lost it: `strip` and `upx` rewrite the
    // file from its sections and discard trailing data. Say so, instead of
    // pretending to be the compiler.
    if fused_host_marked() {
        eprintln!(
            "morrow: this executable has no Morrow payload. `strip`, `upx` or a copy that keeps only ELF sections removed it. Rebuild with `morrow build --fused`."
        );
        return ExitCode::from(1);
    }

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
        "new" => command_new(&arguments[1..]),
        "init" => command_init(),
        "run" => command_run(&arguments[1..]),
        "build" => command_build(&arguments[1..]),
        "vm" => command_vm(&arguments[1..]),
        "lsp" => match morrow_lsp::run_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("morrow lsp: {error}");
                ExitCode::from(1)
            }
        },
        "target" => command_target(&arguments[1..]),
        "check" => command_check(&arguments[1..]),
        "test" => command_test(&arguments[1..]),
        "clean" => {
            println!(
                "nothing to clean: builds are written where you ask; downloaded MorrowVM runtimes are kept in `{}`",
                registry::cache_root().join("runtimes").display()
            );
            ExitCode::SUCCESS
        }
        "doc" => ecosystem::command_doc(&arguments[1..]),
        "audit" => command_audit(&arguments[1..]),
        "package" => ecosystem::command_package(&arguments[1..]),
        "inspect" => ecosystem::command_inspect(&arguments[1..]),
        "pkg" => pkg::command_pkg(&arguments[1..]),
        "add" => pkg::command_add(&arguments[1..]),
        "remove" => pkg::command_remove(&arguments[1..]),
        "install" => pkg::command_install(&arguments[1..]),
        "update" => pkg::command_update(&arguments[1..]),
        "publish" => pkg::command_package_publish(&arguments[1..], "publish"),
        "search" => pkg::command_search(&arguments[1..]),
        "toolchain" => toolchain::command_toolchain(&arguments[1..]),
        "registry" => command_registry(&arguments[1..]),
        "plugin" => ecosystem::command_plugin(&arguments[1..]),
        "fmt" | "lint" | "repl" => {
            eprintln!(
                "morrow {command}: not implemented yet. This version implements new, init, run, build, vm, lsp, target, check, test, doc, audit, package, inspect, pkg, add, remove, install, update, publish, search, toolchain, registry and plugin."
            );
            ExitCode::from(2)
        }
        other => {
            if let Some(code) = ecosystem::try_run_plugin(other, &arguments[1..]) {
                return code;
            }
            eprintln!("morrow: unknown command `{other}`");
            print_help();
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "morrow {VERSION}\n\
         One language. One semantics. Four execution models.\n\n\
         Usage: morrow <command> [options]\n\n\
         Language:\n\
           new NAME        create an application project in ./NAME\n\
           new --lib NAME  create a Morrow library project\n\
           new --native-library NAME  create a C library project\n\
           new --toolchain NAME  create a declarative toolchain project\n\
           init            create a project in the current directory\n\
           run [FILE] [ARGS...]  check and execute (default: src/main.morrow)\n\
           run --native [FILE]     build and run natively in a temporary folder\n\
           run --bytecode [FILE]   build a temporary .mbc image and run it\n\
           build [FILE]    build a native executable (default)\n\
           build --bytecode [FILE]  build a portable .mbc image\n\
           build --fused [FILE]     fuse the VM and image into one executable\n\
           build --fused --target NAME... [FILE]\n\
                            fuse with a prebuilt MorrowVM runtime; repeat\n\
                            --target or use `--target all` for all five targets\n\
           build --fused-vm --target NAME... [FILE]\n\
                            VM-fused build: prebuilt MorrowVM runtime +\n\
                            embedded MPK payload, never invokes a C compiler;\n\
                            pure Morrow or packaged shared C libraries; repeat\n\
                            --target or use `--target all` (default: host)\n\
           vm FILE|PKG [ARGS...]  run a bytecode image or package through the VM\n\
           lsp             run the language server on stdin/stdout\n\
           target list      list native targets, MorrowVM runtime targets and compilers\n\
           check [FILE]    parse and type-check only\n\
           test [FILE]     run every @test function\n\
           doc [FILE]      list public declarations\n\
           audit [FILE]    report capabilities and unsafe blocks\n\
           clean           report that there is no build cache\n\
           version         print the version\n\n\
         Packages and registries:\n\
           pkg <command>   search, info, install, add, remove, update, tree,\n\
                           download, publish, verify, keygen, sign, yank, owners,\n\
                           report, register, login, logout, whoami, token\n\
           package [DIR]   build a .mpk package from a project\n\
           inspect PKG     show package metadata and entries\n\
           add [--dev] NAME|--path DIR|--git URL  add a dependency\n\
           remove [--dev] NAME          remove a dependency\n\
           install [DIR]   resolve dependencies and write morrow.lock\n\
           update          refresh registry dependencies\n\
           publish [--dry-run] [--sign KEY]  publish to a registry\n\
           search TEXT     search a registry\n\
           registry serve  serve the registry API and website over HTTP\n\n\
         Toolchains and plugins:\n\
           toolchain ...   install, list, info, use, remove custom toolchains\n\
           plugin ...      list, install, remove or inspect CLI plugins\n\n\
         Build options:\n\
           -o, --output PATH   output path\n\
           --release           -O2 (same as -O2)\n\
           -O0 -O1 -O2 -O3 -Os -Oz   optimisation level (default -O0)\n\
           --target NAME       native target; with --fused or --fused-vm repeatable\n\
                               MorrowVM target\n\
                               (linux-x86_64, linux-aarch64, macos-x86_64,\n\
                               macos-aarch64, windows-x86_64, or all)\n\
           --runtime-tag TAG   MorrowVM release tag to download (default v0.6.4)\n\
           --offline           use only cached MorrowVM runtimes\n\
           --no-download       never download missing MorrowVM runtimes\n\
           --toolchain NAME    build or run with an installed toolchain\n\
           --cc PATH           C compiler for the built-in native backend\n\
           --emit-c PATH       keep the generated C source\n\
           --asset PATH        embed one asset (repeatable; native/fused/fused-vm/bytecode)\n\
           --assets DIR        embed a directory tree (repeatable; native/fused/fused-vm/bytecode)\n\n\
         Package options:\n\
           --registry URL|DIR  local registry directory or http(s) registry URL\n\
           --offline           install only from caches\n\
           --json              machine-readable output where supported\n\n\
         Not implemented yet: fmt, lint, repl.\n\n\
         Plugin commands appear below when installed.\n\n\
         Exit codes: 0 success, 1 compile/runtime failure, 2 usage error."
    );
    let plugin_lines = ecosystem::plugin_help_lines();
    if !plugin_lines.is_empty() {
        println!("\nPlugins:");
        for line in plugin_lines {
            println!("  {line}");
        }
    }
}

fn command_registry(arguments: &[String]) -> ExitCode {
    let Some(subcommand) = arguments.first().map(String::as_str) else {
        eprintln!("morrow registry: use `morrow registry serve [--root DIR] [--bind ADDR] [--website DIR]`");
        return ExitCode::from(2);
    };
    match subcommand {
        "help" | "--help" | "-h" => {
            println!(
                "morrow registry — run the package registry API and website\n\n\
                 Usage: morrow registry serve [options]\n\n\
                 Options:\n\
                   --root DIR      registry storage directory (default: .morrow-registry)\n\
                   --bind ADDR     listen address (default: 127.0.0.1:8787)\n\
                   --website DIR   serve the website from DIR at /\n\n\
                 The server stores accounts, packages and metadata in --root. Put it\n\
                 behind a TLS reverse proxy for public use; the CLI supports https://."
            );
            ExitCode::SUCCESS
        }
        "serve" => {
            let mut root = std::env::var_os("MORROW_REGISTRY_ROOT")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(".morrow-registry"));
            let mut bind = std::env::var("MORROW_REGISTRY_BIND")
                .unwrap_or_else(|_| "127.0.0.1:8787".to_string());
            let mut website: Option<std::path::PathBuf> = None;
            let mut index = 1;
            while index < arguments.len() {
                match arguments[index].as_str() {
                    "--root" | "-r" => {
                        index += 1;
                        match arguments.get(index) {
                            Some(value) => root = std::path::PathBuf::from(value),
                            None => {
                                eprintln!("morrow registry serve: --root needs a directory");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    "--bind" | "-b" | "--address" => {
                        index += 1;
                        match arguments.get(index) {
                            Some(value) => bind = value.clone(),
                            None => {
                                eprintln!("morrow registry serve: --bind needs an address");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    "--website" => {
                        index += 1;
                        match arguments.get(index) {
                            Some(value) => website = Some(std::path::PathBuf::from(value)),
                            None => {
                                eprintln!("morrow registry serve: --website needs a directory");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    other => {
                        eprintln!("morrow registry serve: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                }
                index += 1;
            }
            if website.is_none() && Path::new("website/index.html").is_file() {
                website = Some(std::path::PathBuf::from("website"));
            }
            let mut config = morrow_registry::server::ServerConfig::new(root, &bind);
            config.website = website;
            match morrow_registry::server::run(config) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("morrow registry serve: {error}");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("morrow registry: unknown subcommand `{other}`");
            ExitCode::from(2)
        }
    }
}

fn command_new(arguments: &[String]) -> ExitCode {
    let mut name = None;
    let mut kind = "application";
    for argument in arguments {
        match argument.as_str() {
            "--lib" | "--library" => kind = "library",
            "--native-library" | "--native" => kind = "native-library",
            "--toolchain" | "--plugin" => kind = "toolchain",
            other if other.starts_with('-') => {
                eprintln!("morrow new: unknown option `{other}`");
                return ExitCode::from(2);
            }
            value => {
                if name.is_some() {
                    eprintln!("morrow new: pass one project name");
                    return ExitCode::from(2);
                }
                name = Some(value.to_string());
            }
        }
    }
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
    let directory = Path::new(&name);
    if directory.exists() {
        eprintln!("morrow new: `{name}` already exists");
        return ExitCode::from(1);
    }
    if let Err(error) = create_project(directory, &name, kind) {
        eprintln!("morrow new: {error}");
        return ExitCode::from(1);
    }
    println!("created `{name}` ({kind})");
    match kind {
        "application" => println!("next: cd {name} && morrow run"),
        "library" => println!("next: cd {name} && morrow package ."),
        _ => println!("next: cd {name} && morrow package ."),
    }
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
    if let Err(error) = create_project(directory, &name, "application") {
        eprintln!("morrow init: {error}");
        return ExitCode::from(1);
    }
    println!("initialised `{name}`");
    ExitCode::SUCCESS
}

fn create_project(directory: &Path, name: &str, kind: &str) -> Result<(), String> {
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    std::fs::write(
        directory.join("morrow.toml"),
        project_template_for(name, kind),
    )
    .map_err(|error| error.to_string())?;
    match kind {
        "library" => {
            std::fs::create_dir_all(directory.join("src")).map_err(|error| error.to_string())?;
            std::fs::write(directory.join("src/lib.morrow"), LIBRARY_TEMPLATE)
                .map_err(|error| error.to_string())?;
        }
        "native-library" => {
            std::fs::create_dir_all(directory.join("headers"))
                .map_err(|error| error.to_string())?;
            std::fs::create_dir_all(directory.join("native")).map_err(|error| error.to_string())?;
            std::fs::write(
                directory.join("headers").join(format!("{name}.h")),
                format!("/* Public C declarations for {name}. */\n"),
            )
            .map_err(|error| error.to_string())?;
        }
        "toolchain" => {
            std::fs::create_dir_all(directory.join("bin")).map_err(|error| error.to_string())?;
            std::fs::write(
                directory.join("toolchain.toml"),
                format!(
                    "[toolchain]\nname = \"{name}\"\nversion = \"0.1.0\"\nkind = \"native\"\ndescription = \"Morrow toolchain {name}\"\nhosts = []\ntargets = []\npermissions = []\n\n# Add [compiler], [vm], [linker], [assembler] or [sdk] sections.\n# A component has `kind` (native, script or morrow) and `command`, a path\n# relative to this directory. Add \"execute\" to permissions and grant it in\n# a consuming project's [toolchain] section to let the CLI run components.\n"
                ),
            )
            .map_err(|error| error.to_string())?;
            let entry = directory.join("bin").join(name);
            std::fs::write(
                &entry,
                format!("#!/bin/sh\necho \"{name} toolchain: $*\"\n"),
            )
            .map_err(|error| error.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o755));
            }
        }
        _ => {
            std::fs::create_dir_all(directory.join("src")).map_err(|error| error.to_string())?;
            std::fs::write(directory.join("src/main.morrow"), HELLO_TEMPLATE)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn load(path: &str) -> Result<(String, Analysis, modules::LoadedModules), ExitCode> {
    let source = match read_source(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("morrow: {error}");
            return Err(ExitCode::from(2));
        }
    };
    let config = match project_syntax_config(Path::new(path)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("morrow: {error}");
            return Err(ExitCode::from(2));
        }
    };
    let loaded_modules = modules::load_project_modules(path, &source);
    for warning in &loaded_modules.warnings {
        eprintln!("morrow: {warning}");
    }
    if !loaded_modules.errors.is_empty() {
        for error in &loaded_modules.errors {
            eprintln!("morrow: {error}");
        }
        return Err(ExitCode::from(1));
    }
    let check_config = if let Some(project) = &loaded_modules.project {
        project.config_for_path(Path::new(path))
    } else {
        CheckConfig {
            oop_mode: loaded_modules.mode,
            current_file: None,
            current_package: None,
        }
    };
    let mut analysis = analyze_with_check_config(
        &source,
        true,
        config.clone(),
        &loaded_modules.apis,
        check_config,
    );
    if let Some(project) = &loaded_modules.project {
        let main_canonical =
            std::fs::canonicalize(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
        if let Some(main_file) = project
            .files
            .iter()
            .find(|file| file.absolute_path == main_canonical)
        {
            for (relative, diagnostic) in &project.diagnostics {
                if relative == &main_file.relative_path {
                    analysis.diagnostics.push(diagnostic.clone());
                }
            }
        }
        for file in &project.files {
            if file.absolute_path == main_canonical {
                continue;
            }
            let mut other = analyze_with_check_config(
                &file.source,
                false,
                config.clone(),
                &project.modules,
                project.config_for_file(file),
            );
            for (relative, diagnostic) in &project.diagnostics {
                if relative == &file.relative_path {
                    other.diagnostics.push(diagnostic.clone());
                }
            }
            if !other.diagnostics.is_empty() {
                analysis.related.push(RelatedFileDiagnostics {
                    path: file.absolute_path.to_string_lossy().to_string(),
                    source: file.source.clone(),
                    diagnostics: other.diagnostics,
                });
            }
        }
    }
    Ok((source, analysis, loaded_modules))
}

fn project_syntax_config(path: &Path) -> Result<morrow_syntax::LeniencyConfig, String> {
    let Some(root) = toolchain::project_for_path(path) else {
        return Ok(morrow_syntax::LeniencyConfig::default());
    };
    if !ecosystem::manifest_path(&root).is_file() {
        return Ok(morrow_syntax::LeniencyConfig::default());
    }
    let manifest = ecosystem::load_manifest(&root)?;
    manifest
        .syntax_config()
        .map_err(|error| format!("invalid `[syntax]` configuration in morrow.toml: {error}"))
}

fn command_run(arguments: &[String]) -> ExitCode {
    let mut path: Option<&str> = None;
    let mut program_args = Vec::new();
    let mut after_separator = false;
    let mut toolchain_flag: Option<String> = None;
    let mut run_native = false;
    let mut run_bytecode = false;
    let mut release = false;
    let mut optimize: Option<morrow_native::OptLevel> = None;
    let mut cc: Option<String> = None;
    let mut target_name = "host".to_string();
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        if after_separator {
            program_args.push(argument.to_string());
        } else if argument == "--" {
            after_separator = true;
        } else if argument == "--toolchain" && path.is_none() {
            index += 1;
            match arguments.get(index) {
                Some(value) => toolchain_flag = Some(value.clone()),
                None => {
                    eprintln!("morrow run: --toolchain needs a toolchain name");
                    return ExitCode::from(2);
                }
            }
        } else if argument == "--native" && path.is_none() {
            run_native = true;
        } else if argument == "--bytecode" && path.is_none() {
            run_bytecode = true;
        } else if argument == "--release" && path.is_none() {
            release = true;
        } else if argument == "--opt" && path.is_none() {
            index += 1;
            let Some(value) = arguments.get(index) else {
                eprintln!("morrow run: --opt needs 0, 1, 2, 3, s or z");
                return ExitCode::from(2);
            };
            let Some(level) = morrow_native::OptLevel::parse(value) else {
                eprintln!("morrow run: --opt needs 0, 1, 2, 3, s or z");
                return ExitCode::from(2);
            };
            optimize = Some(level);
        } else if argument == "--cc" && path.is_none() {
            index += 1;
            let Some(value) = arguments.get(index) else {
                eprintln!("morrow run: --cc needs a compiler path");
                return ExitCode::from(2);
            };
            cc = Some(value.clone());
        } else if argument == "--target" && path.is_none() {
            index += 1;
            let Some(value) = arguments.get(index) else {
                eprintln!("morrow run: --target needs a target name");
                return ExitCode::from(2);
            };
            target_name = value.clone();
        } else if path.is_none() && argument.starts_with('-') {
            eprintln!("morrow run: unknown option `{argument}`");
            return ExitCode::from(2);
        } else if path.is_none() {
            path = Some(argument);
        } else {
            // Everything after the input file belongs to the program. This is
            // what `morrow run app.morrow one two` must mean for a script.
            program_args.push(argument.to_string());
        }
        index += 1;
    }
    let path = match resolve_main_path(path) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow run: {error}");
            return ExitCode::from(2);
        }
    };
    let (source, analysis, loaded_modules) = match load(&path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    if !analysis.diagnostics.is_empty() {
        eprint!("{}", analysis.render(&path, &source));
    }
    let project = toolchain::project_for_path(Path::new(&path));
    let pin_project = if std::env::var_os("MORROW_TOOLCHAIN_ACTIVE").is_some() {
        None
    } else {
        project.as_deref()
    };
    let selected = match toolchain::select(pin_project, toolchain_flag.as_deref()) {
        Ok(selected) => selected,
        Err(error) => {
            eprintln!("morrow run: {error}");
            return ExitCode::from(1);
        }
    };
    if let Some((chosen, project_manifest)) = selected {
        if let Err(error) = toolchain::ensure_runnable(&chosen, &project_manifest, "host") {
            eprintln!("morrow run: {error}");
            return ExitCode::from(1);
        }
        if loaded_modules.program_uses_native_library(&analysis.program) {
            eprintln!(
                "morrow run: this program uses a C library; a toolchain VM cannot call C functions"
            );
            return ExitCode::from(1);
        }
        let payload = match bytecode_image_with_modules(
            &path,
            source.len(),
            &analysis.program,
            &analysis.types,
            &analysis.conversions,
            Vec::new(),
            loaded_modules.bytecode_modules(),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                eprintln!("morrow run: {error}");
                return ExitCode::from(1);
            }
        };
        let temporary = std::env::temp_dir().join(format!(
            "morrow-toolchain-run-{}-{}.mbc",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        if let Err(error) = std::fs::write(&temporary, &payload) {
            eprintln!("morrow run: cannot write temporary image: {error}");
            return ExitCode::from(1);
        }
        let mut vm_args = vec![temporary.display().to_string()];
        vm_args.extend(program_args);
        let project_dir = project
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let result = toolchain::run_component(&chosen, "vm", &vm_args, &project_dir);
        let _ = std::fs::remove_file(&temporary);
        return match result {
            Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
            Err(error) => {
                eprintln!("morrow run: {error}");
                ExitCode::from(1)
            }
        };
    }
    if run_native && run_bytecode {
        eprintln!("morrow run: choose only one of --native and --bytecode");
        return ExitCode::from(2);
    }
    let use_native = run_native
        || (!run_bytecode && loaded_modules.program_uses_native_library(&analysis.program));
    if use_native {
        return run_native_temporary(
            &path,
            &source,
            &analysis,
            &loaded_modules,
            &program_args,
            release,
            optimize,
            cc.as_deref(),
            &target_name,
        );
    }
    if run_bytecode {
        if loaded_modules.program_uses_native_library(&analysis.program) {
            eprintln!("morrow run: this program uses a C library; a bytecode image cannot call C functions. Drop --bytecode to build and run it natively.");
            return ExitCode::from(2);
        }
        let payload = match bytecode_image_with_modules(
            &path,
            source.len(),
            &analysis.program,
            &analysis.types,
            &analysis.conversions,
            Vec::new(),
            loaded_modules.bytecode_modules(),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                eprintln!("morrow run: {error}");
                return ExitCode::from(1);
            }
        };
        return run_image(&payload, program_args);
    }
    let result = execute_with_modules(
        &analysis.program,
        &analysis.types,
        &analysis.conversions,
        loaded_modules.runtime,
        program_args,
    );
    print!("{}", result.stdout);
    eprint!("{}", result.stderr);
    ExitCode::from(result.exit_code.clamp(0, 255) as u8)
}

#[allow(clippy::too_many_arguments)]
fn run_native_temporary(
    path: &str,
    source: &str,
    analysis: &Analysis,
    loaded_modules: &modules::LoadedModules,
    program_args: &[String],
    release: bool,
    optimize: Option<morrow_native::OptLevel>,
    cc: Option<&str>,
    target_name: &str,
) -> ExitCode {
    let Some(target) = morrow_native::resolve(target_name) else {
        eprintln!("morrow run: unknown target `{target_name}`; run `morrow target list`");
        return ExitCode::from(2);
    };
    let optimize = optimize.unwrap_or(if release {
        morrow_native::OptLevel::O2
    } else {
        morrow_native::OptLevel::O0
    });
    let directory = std::env::temp_dir().join(format!(
        "morrow-run-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    if let Err(error) = std::fs::create_dir_all(&directory) {
        eprintln!("morrow run: cannot create temporary build directory: {error}");
        return ExitCode::from(1);
    }
    let executable = directory.join(morrow_native::output_name(Path::new(path)));
    let options = morrow_native::BuildOptions {
        output: executable,
        optimize,
        target,
        cc: cc.map(str::to_string),
        emit_c: None,
        assets: Vec::new(),
    };
    let (native_modules, libraries) =
        match loaded_modules.native_modules_for_target(&options.target) {
            Ok(modules) => modules,
            Err(error) => {
                eprintln!("morrow run: {error}");
                let _ = std::fs::remove_dir_all(&directory);
                return ExitCode::from(1);
            }
        };
    let report = match morrow_native::build_with_modules(
        &analysis.program,
        &analysis.types,
        &options,
        &native_modules,
        &libraries,
    ) {
        Ok(report) => report,
        Err(morrow_native::NativeError::Diagnostics(diagnostics)) => {
            eprint!("{}", render_all(path, source, &diagnostics));
            let _ = std::fs::remove_dir_all(&directory);
            return ExitCode::from(1);
        }
        Err(error) => {
            eprintln!("morrow run: {error}");
            let _ = std::fs::remove_dir_all(&directory);
            return ExitCode::from(1);
        }
    };
    let status = std::process::Command::new(&report.output)
        .args(program_args)
        .status();
    let _ = std::fs::remove_dir_all(&directory);
    match status {
        Ok(status) => match status.code() {
            Some(code) => ExitCode::from(code.clamp(0, 255) as u8),
            None => ExitCode::from(1),
        },
        Err(error) => {
            eprintln!("morrow run: cannot run the built program: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_image(payload: &[u8], args: Vec<String>) -> ExitCode {
    match morrow_vm::run_image(payload, args) {
        Ok(result) => {
            print!("{}", result.stdout);
            eprint!("{}", result.stderr);
            ExitCode::from(result.exit_code.clamp(0, 255) as u8)
        }
        Err(error) => {
            eprintln!("morrow vm: {error}");
            ExitCode::from(1)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuildMode {
    Native,
    Bytecode,
    Fused,
    FusedVm,
}

fn selected_vm_fused_targets(
    names: &[String],
) -> Result<Vec<&'static runtime::RuntimeTarget>, String> {
    if names.is_empty() || (names.len() == 1 && names[0] == "host") {
        let Some(id) = runtime::host_runtime_target_id() else {
            return Err(format!(
                "this host ({}/{}) has no published MorrowVM runtime target; pass --target with one of: {} (or all)",
                std::env::consts::OS,
                std::env::consts::ARCH,
                runtime::runtime_target_ids().join(", ")
            ));
        };
        return runtime::resolve_runtime_target(id)
            .map(|target| vec![target])
            .ok_or_else(|| format!("host runtime target `{id}` is not published"));
    }
    if names.iter().any(|name| name == "host") {
        return Err(
            "`host` cannot be combined with other --fused-vm targets; use runtime target names or `--target all`"
                .to_string(),
        );
    }
    runtime::expand_runtime_targets(names)
}

fn runtime_app_name(path: &Path, project_root: Option<&Path>) -> String {
    if let Some(root) = project_root {
        if let Ok(manifest) = ecosystem::load_manifest(root) {
            let name = manifest.package.name.trim();
            if !name.is_empty()
                && name != "."
                && name != ".."
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
            {
                return name.to_string();
            }
        }
    }
    morrow_native::output_name(path)
}

fn fused_target_output_path(
    output: &Option<PathBuf>,
    target: &runtime::RuntimeTarget,
    multiple: bool,
    app_name: &str,
) -> PathBuf {
    let executable = format!("{app_name}{}", runtime::executable_suffix(target));
    if multiple {
        output
            .clone()
            .unwrap_or_else(|| PathBuf::from("dist"))
            .join(target.id)
            .join(executable)
    } else if let Some(path) = output {
        path.clone()
    } else {
        PathBuf::from("dist").join(target.id).join(executable)
    }
}

fn resolve_c_library_runtime_targets(
    names: &[String],
) -> Result<Option<Vec<&'static runtime::RuntimeTarget>>, String> {
    let uses_runtime_target = names
        .iter()
        .any(|name| name == "all" || runtime::resolve_runtime_target(name).is_some());
    if !uses_runtime_target {
        return Ok(None);
    }
    let mixed: Vec<&str> = names
        .iter()
        .filter(|name| name.as_str() != "all" && runtime::resolve_runtime_target(name).is_none())
        .map(String::as_str)
        .collect();
    if !mixed.is_empty() {
        return Err(format!(
            "`--target` mixes MorrowVM runtime targets with unsupported or native targets ({}); use runtime targets such as linux-x86_64, or one native target from `morrow target list`",
            mixed
                .iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    runtime::expand_runtime_targets(names).map(Some)
}

fn command_build(arguments: &[String]) -> ExitCode {
    let mut path: Option<String> = None;
    let mut output: Option<PathBuf> = None;
    let mut mode = BuildMode::Native;
    let mut optimize: Option<morrow_native::OptLevel> = None;
    let mut release = false;
    let mut target_names: Vec<String> = Vec::new();
    let mut cc: Option<String> = None;
    let mut emit_c: Option<PathBuf> = None;
    let mut asset_files: Vec<String> = Vec::new();
    let mut asset_directories: Vec<String> = Vec::new();
    let mut mode_explicit = false;
    let mut toolchain_flag: Option<String> = None;
    let mut offline = false;
    let mut no_download = false;
    let mut runtime_tag: Option<String> = None;

    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        match argument {
            "-o" | "--output" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --output needs a path");
                };
                output = Some(PathBuf::from(value));
            }
            "--bytecode" => {
                if mode_explicit && mode != BuildMode::Bytecode {
                    return usage("morrow build: choose only one of --bytecode and --fused");
                }
                mode = BuildMode::Bytecode;
                mode_explicit = true;
            }
            "--fused" => {
                if mode_explicit && mode != BuildMode::Fused {
                    return usage("morrow build: choose only one of --bytecode and --fused");
                }
                mode = BuildMode::Fused;
                mode_explicit = true;
            }
            "--fused-vm" => {
                if mode_explicit && mode != BuildMode::FusedVm {
                    return usage("morrow build: choose only one build mode");
                }
                mode = BuildMode::FusedVm;
                mode_explicit = true;
            }
            "--native" => {
                if mode_explicit && mode != BuildMode::Native {
                    return usage("morrow build: choose only one build mode");
                }
                mode = BuildMode::Native;
                mode_explicit = true;
            }
            "--release" => release = true,
            "--opt" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --opt needs 0, 1, 2, 3, s or z");
                };
                let Some(level) = morrow_native::OptLevel::parse(value) else {
                    return usage("morrow build: --opt needs 0, 1, 2, 3, s or z");
                };
                optimize = Some(level);
            }
            "--target" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --target needs a target name");
                };
                target_names.push(value.clone());
            }
            "--offline" => offline = true,
            "--no-download" => no_download = true,
            "--runtime-tag" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --runtime-tag needs a release tag such as v0.6.2");
                };
                runtime_tag = Some(value.clone());
            }
            "--toolchain" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --toolchain needs a toolchain name");
                };
                toolchain_flag = Some(value.clone());
            }
            "--cc" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --cc needs a compiler path");
                };
                cc = Some(value.clone());
            }
            "--emit-c" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --emit-c needs a path");
                };
                emit_c = Some(PathBuf::from(value));
            }
            "--asset" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --asset needs a file");
                };
                asset_files.push(value.clone());
            }
            "--assets" => {
                index += 1;
                let Some(value) = arguments.get(index) else {
                    return usage("morrow build: --assets needs a directory");
                };
                asset_directories.push(value.clone());
            }
            other if other.starts_with("-O") && other.len() > 2 => {
                let Some(level) = morrow_native::OptLevel::parse(&other[2..]) else {
                    return usage(
                        "morrow build: optimisation levels are -O0, -O1, -O2, -O3, -Os and -Oz",
                    );
                };
                optimize = Some(level);
            }
            other if other.starts_with('-') => {
                eprintln!("morrow build: unknown option `{other}`");
                return ExitCode::from(2);
            }
            value => {
                if path.is_some() {
                    return usage("morrow build: pass one input file");
                }
                path = Some(value.to_string());
            }
        }
        index += 1;
    }

    if mode == BuildMode::Native && target_names.len() > 1 {
        return usage(
            "morrow build: native builds accept one --target; use `morrow build --fused --target NAME` for multiple MorrowVM targets",
        );
    }
    if mode == BuildMode::FusedVm {
        if let Err(error) = selected_vm_fused_targets(&target_names) {
            eprintln!("morrow build: {error}");
            return ExitCode::from(2);
        }
    }
    if mode == BuildMode::Fused
        && target_names.len() > 1
        && target_names.iter().any(|target| target == "host")
    {
        return usage(
            "morrow build: `host` cannot be combined with other --fused targets; use runtime target names or `--target all`",
        );
    }
    if mode == BuildMode::Bytecode && target_names.iter().any(|target| target != "host") {
        eprintln!("morrow build: bytecode is target independent; drop --target");
        return ExitCode::from(2);
    }
    // Validate fused target lists before reading, checking or compiling source.
    // Native target names stay valid for the C-library native fallback; unknown
    // names and mixed lists are rejected here instead of after compilation.
    if mode == BuildMode::Fused && !target_names.is_empty() {
        let legacy_host_only = target_names.len() == 1 && target_names[0] == "host";
        if !legacy_host_only {
            let any_runtime = target_names
                .iter()
                .any(|name| name == "all" || runtime::resolve_runtime_target(name).is_some());
            let all_runtime_or_all = target_names
                .iter()
                .all(|name| name == "all" || runtime::resolve_runtime_target(name).is_some());
            if all_runtime_or_all {
                if let Err(error) = runtime::expand_runtime_targets(&target_names) {
                    eprintln!("morrow build: {error}");
                    return ExitCode::from(2);
                }
            } else if any_runtime {
                if let Err(error) = resolve_c_library_runtime_targets(&target_names) {
                    eprintln!("morrow build: {error}");
                    return ExitCode::from(2);
                }
            } else if target_names
                .iter()
                .any(|name| morrow_native::resolve(name).is_none())
            {
                if let Err(error) = runtime::expand_runtime_targets(&target_names) {
                    eprintln!("morrow build: {error}");
                    return ExitCode::from(2);
                }
            }
        }
    }
    let target_name = target_names
        .first()
        .cloned()
        .unwrap_or_else(|| "host".to_string());

    let optimize = optimize.unwrap_or(if release {
        morrow_native::OptLevel::O2
    } else {
        morrow_native::OptLevel::O0
    });

    let path = match resolve_main_path(path.as_deref()) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow build: {error}");
            return ExitCode::from(2);
        }
    };
    let (source, analysis, loaded_modules) = match load(&path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    if !analysis.diagnostics.is_empty() {
        eprint!("{}", analysis.render(&path, &source));
    }
    let project = toolchain::project_for_path(Path::new(&path));
    let pin_project = if std::env::var_os("MORROW_TOOLCHAIN_ACTIVE").is_some() {
        None
    } else {
        project.as_deref()
    };
    let selected = match toolchain::select(pin_project, toolchain_flag.as_deref()) {
        Ok(selected) => selected,
        Err(error) => {
            eprintln!("morrow build: {error}");
            return ExitCode::from(1);
        }
    };
    if let Some((chosen, project_manifest)) = selected {
        if mode != BuildMode::Native {
            eprintln!("morrow build: --toolchain selects a compiler for native builds; use `morrow run --toolchain` to run with a custom VM");
            return ExitCode::from(2);
        }
        if !asset_files.is_empty() || !asset_directories.is_empty() {
            eprintln!("morrow build: toolchain builds do not embed assets; use the built-in native backend");
            return ExitCode::from(2);
        }
        if cc.is_some() || emit_c.is_some() || optimize != morrow_native::OptLevel::O0 || release {
            eprintln!("morrow build: --cc, --emit-c and optimisation flags apply to the built-in C backend; a toolchain receives its own flags");
            return ExitCode::from(2);
        }
        let Some(target) = morrow_native::resolve(&target_name) else {
            eprintln!("morrow build: unknown target `{target_name}`; run `morrow target list`");
            return ExitCode::from(2);
        };
        if let Err(error) = toolchain::ensure_runnable(&chosen, &project_manifest, &target.name) {
            eprintln!("morrow build: {error}");
            return ExitCode::from(1);
        }
        let output = output.unwrap_or_else(|| {
            let stem = morrow_native::output_name(Path::new(&path));
            PathBuf::from(stem)
        });
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(error) = std::fs::create_dir_all(parent) {
                    eprintln!(
                        "morrow build: cannot create `{}`: {error}",
                        parent.display()
                    );
                    return ExitCode::from(1);
                }
            }
        }
        let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let source_abs = std::fs::canonicalize(&path).unwrap_or_else(|_| current.join(&path));
        let output_abs = if output.is_absolute() {
            output.clone()
        } else {
            current.join(&output)
        };
        let compiler_args = vec![
            source_abs.display().to_string(),
            "-o".to_string(),
            output_abs.display().to_string(),
            "--target".to_string(),
            target.name.to_string(),
        ];
        let project_dir = project.clone().unwrap_or(current);
        return match toolchain::run_component(&chosen, "compiler", &compiler_args, &project_dir) {
            Ok(0) => {
                if !output.exists() {
                    eprintln!(
                        "morrow build: toolchain `{}` compiler exited 0 but did not create `{}`",
                        chosen.name,
                        output.display()
                    );
                    ExitCode::from(1)
                } else {
                    println!(
                        "built `{}` with toolchain `{}` {} ({})",
                        output.display(),
                        chosen.name,
                        chosen.version,
                        target.name
                    );
                    ExitCode::SUCCESS
                }
            }
            Ok(code) => {
                eprintln!(
                    "morrow build: toolchain `{}` compiler failed with exit code {code}",
                    chosen.name
                );
                ExitCode::from(1)
            }
            Err(error) => {
                eprintln!("morrow build: {error}");
                ExitCode::from(1)
            }
        };
    }

    let uses_native_library = loaded_modules.program_uses_native_library(&analysis.program);

    // A native build, or the legacy `--fused` C-library fallback with no
    // explicit target, is a standalone native executable. It does not use the
    // MorrowVM runtime.
    if mode == BuildMode::Native
        || (mode == BuildMode::Fused && uses_native_library && target_names.is_empty())
    {
        let assets = match collect_native_assets(&asset_files, &asset_directories) {
            Ok(assets) => assets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(1);
            }
        };
        let output = output.unwrap_or_else(|| {
            let stem = morrow_native::output_name(Path::new(&path));
            PathBuf::from(stem)
        });
        let Some(target) = morrow_native::resolve(&target_name) else {
            eprintln!("morrow build: unknown target `{target_name}`; run `morrow target list`");
            return ExitCode::from(2);
        };
        let options = morrow_native::BuildOptions {
            output: output.clone(),
            optimize,
            target,
            cc: cc.clone(),
            emit_c: emit_c.clone(),
            assets,
        };
        let (native_modules, libraries) =
            match loaded_modules.native_modules_for_target(&options.target) {
                Ok(modules) => modules,
                Err(error) => {
                    eprintln!("morrow build: {error}");
                    return ExitCode::from(1);
                }
            };
        return match morrow_native::build_with_modules(
            &analysis.program,
            &analysis.types,
            &options,
            &native_modules,
            &libraries,
        ) {
            Ok(report) => {
                println!(
                    "built native executable `{}` ({}, {}) with {}",
                    report.output.display(),
                    options.target.name,
                    optimize.flag(),
                    report.compiler
                );
                if let Some(c_source) = &report.c_source {
                    println!("kept C source at `{}`", c_source.display());
                }
                ExitCode::SUCCESS
            }
            Err(morrow_native::NativeError::Diagnostics(diagnostics)) => {
                eprint!("{}", render_all(&path, &source, &diagnostics));
                ExitCode::from(1)
            }
            Err(error) => {
                eprintln!("morrow build: {error}");
                ExitCode::from(1)
            }
        };
    }

    if mode == BuildMode::FusedVm {
        if cc.is_some() || emit_c.is_some() {
            eprintln!(
                "morrow build: --cc and --emit-c apply to native builds only; --fused-vm never invokes a C compiler"
            );
            return ExitCode::from(2);
        }
        let selected = match selected_vm_fused_targets(&target_names) {
            Ok(targets) => targets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(2);
            }
        };
        let cache_root = registry::cache_root().join("runtimes");
        let options = runtime::RuntimeOptions::from_env(
            cache_root,
            offline,
            no_download,
            runtime_tag.as_deref(),
        );
        let mut manager = runtime::RuntimeManager::new(options);
        let app_name = runtime_app_name(Path::new(&path), project.as_deref());
        let multiple = selected.len() > 1;
        let mut failures = 0usize;
        for target in &selected {
            let output_path = fused_target_output_path(&output, target, multiple, &app_name);
            let result = (|| -> Result<(usize, usize, Option<usize>), String> {
                let mut assets: Vec<morrow_bytecode::Asset> =
                    collect_native_assets(&asset_files, &asset_directories)?
                        .into_iter()
                        .map(|(name, bytes)| morrow_bytecode::Asset { name, bytes })
                        .collect();
                let mut bundled_libraries = None;
                if uses_native_library {
                    let native = loaded_modules
                        .vm_fused_native_for_target(target.id)?
                        .ok_or_else(|| {
                            format!(
                                "this application imports a C library, but no packaged native-library dependency was found for target `{}`",
                                target.id
                            )
                        })?;
                    let (libraries, functions, structs) = native;
                    if libraries.is_empty() {
                        return Err(format!(
                            "packaged C libraries provided no loadable shared library for target `{}`",
                            target.id
                        ));
                    }
                    let mut manifest = morrow_interpreter::ffi::FfiManifest {
                        version: morrow_interpreter::ffi::FFI_MANIFEST_VERSION,
                        target: target.id.to_string(),
                        libraries: Vec::new(),
                        functions,
                        structs,
                    };
                    for (file, bytes) in libraries {
                        let asset_name =
                            format!("{}{}", morrow_interpreter::ffi::NATIVE_LIBRARY_PREFIX, file);
                        if assets.iter().any(|asset| asset.name == asset_name) {
                            return Err(format!(
                                "an application asset collides with the reserved native-library path `{asset_name}`; rename the asset"
                            ));
                        }
                        if manifest.libraries.contains(&asset_name) {
                            continue;
                        }
                        manifest.libraries.push(asset_name.clone());
                        assets.push(morrow_bytecode::Asset {
                            name: asset_name,
                            bytes,
                        });
                    }
                    bundled_libraries = Some(manifest.libraries.len());
                    if assets
                        .iter()
                        .any(|asset| asset.name == morrow_interpreter::ffi::NATIVE_MANIFEST_ASSET)
                    {
                        return Err(format!(
                            "an application asset collides with the reserved FFI manifest path `{}`",
                            morrow_interpreter::ffi::NATIVE_MANIFEST_ASSET
                        ));
                    }
                    let manifest_bytes = serde_json::to_vec(&manifest)
                        .map_err(|error| format!("cannot encode FFI manifest: {error}"))?;
                    assets.push(morrow_bytecode::Asset {
                        name: morrow_interpreter::ffi::NATIVE_MANIFEST_ASSET.to_string(),
                        bytes: manifest_bytes,
                    });
                }
                let payload = bytecode_image_with_modules(
                    &path,
                    source.len(),
                    &analysis.program,
                    &analysis.types,
                    &analysis.conversions,
                    assets,
                    loaded_modules.bytecode_modules(),
                )?;
                let runtime_path = manager.executable_for(target)?;
                let bytes = fuse_runtime_executable_vm(&runtime_path, target.id, &payload)?;
                if let Some(parent) = output_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|error| {
                            format!("cannot create `{}`: {error}", parent.display())
                        })?;
                    }
                }
                write_executable(&output_path, &bytes)?;
                Ok((bytes.len(), payload.len(), bundled_libraries))
            })();
            match result {
                Ok((total_size, payload_size, bundled_libraries)) => {
                    let libraries = match bundled_libraries {
                        Some(count) => format!(
                            ", {count} bundled native librar{}",
                            if count == 1 { "y" } else { "ies" }
                        ),
                        None => String::new(),
                    };
                    println!(
                        "built VM-fused executable for {} `{}` ({} total, prebuilt MorrowVM runtime + embedded MPK payload {}{}, format {}.{}); no native compiler was used",
                        target.id,
                        output_path.display(),
                        human_size(total_size),
                        human_size(payload_size),
                        libraries,
                        morrow_bytecode::FORMAT_MAJOR,
                        morrow_bytecode::FORMAT_MINOR
                    );
                }
                Err(error) => {
                    eprintln!("morrow build: target {}: {error}", target.id);
                    failures += 1;
                }
            }
        }
        if failures > 0 {
            eprintln!(
                "morrow build: {failures} of {} targets failed",
                selected.len()
            );
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }

    if cc.is_some() || emit_c.is_some() {
        eprintln!("morrow build: --cc and --emit-c apply to native builds only");
        return ExitCode::from(2);
    }

    // C-library applications never use the VM runtime. With explicit targets,
    // map MorrowVM target names to the matching native target and compile with
    // the native backend using each dependency's packaged libraries for that
    // target. Missing target libraries and missing cross compilers are reported
    // instead of falling back to host libraries or the host compiler.
    if mode == BuildMode::Fused && uses_native_library && !target_names.is_empty() {
        let assets = match collect_native_assets(&asset_files, &asset_directories) {
            Ok(assets) => assets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(1);
            }
        };
        let runtime_targets = match resolve_c_library_runtime_targets(&target_names) {
            Ok(targets) => targets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(2);
            }
        };
        if let Some(selected) = runtime_targets {
            if emit_c.is_some() && selected.len() > 1 {
                return usage("morrow build: --emit-c needs one target");
            }
            let multiple = selected.len() > 1;
            let app_name = runtime_app_name(Path::new(&path), project.as_deref());
            let mut failures = 0usize;
            for runtime_target in &selected {
                let native_name = runtime::native_target_for_runtime(runtime_target.id)
                    .expect("every runtime target has a native target mapping");
                let Some(native_target) = morrow_native::resolve(native_name) else {
                    eprintln!(
                        "morrow build: target {}: native target `{native_name}` is unknown",
                        runtime_target.id
                    );
                    failures += 1;
                    continue;
                };
                let executable =
                    format!("{app_name}{}", runtime::executable_suffix(runtime_target));
                let output_path = if multiple {
                    output
                        .clone()
                        .unwrap_or_else(|| PathBuf::from("dist"))
                        .join(runtime_target.id)
                        .join(executable)
                } else if let Some(path) = &output {
                    path.clone()
                } else {
                    PathBuf::from("dist")
                        .join(runtime_target.id)
                        .join(executable)
                };
                let options = morrow_native::BuildOptions {
                    output: output_path.clone(),
                    optimize,
                    target: native_target.clone(),
                    cc: cc.clone(),
                    emit_c: emit_c.clone(),
                    assets: assets.clone(),
                };
                let (native_modules, libraries) =
                    match loaded_modules.native_modules_for_target(&options.target) {
                        Ok(modules) => modules,
                        Err(error) => {
                            eprintln!("morrow build: target {}: {error}", runtime_target.id);
                            failures += 1;
                            continue;
                        }
                    };
                match morrow_native::build_with_modules(
                    &analysis.program,
                    &analysis.types,
                    &options,
                    &native_modules,
                    &libraries,
                ) {
                    Ok(report) => {
                        println!(
                            "built native executable `{}` ({}, {}) with {} (C-library application: standalone native executable, not VM-fused)",
                            report.output.display(),
                            options.target.name,
                            optimize.flag(),
                            report.compiler
                        );
                        if let Some(c_source) = &report.c_source {
                            println!("kept C source at `{}`", c_source.display());
                        }
                    }
                    Err(morrow_native::NativeError::Diagnostics(diagnostics)) => {
                        eprint!("{}", render_all(&path, &source, &diagnostics));
                        eprintln!(
                            "morrow build: target {}: native backend refused the program",
                            runtime_target.id
                        );
                        failures += 1;
                    }
                    Err(error) => {
                        eprintln!("morrow build: target {}: {error}", runtime_target.id);
                        failures += 1;
                    }
                }
            }
            if failures > 0 {
                eprintln!(
                    "morrow build: {failures} of {} targets failed",
                    selected.len()
                );
                return ExitCode::from(1);
            }
            return ExitCode::SUCCESS;
        }
        if target_names.len() > 1 {
            return usage("morrow build: C-library native builds accept one native target name; use MorrowVM target names such as linux-x86_64 or windows-x86_64 (or `--target all`) for multiple targets");
        }
        let Some(native_target) = morrow_native::resolve(&target_name) else {
            eprintln!(
                "morrow build: unknown target `{target_name}`; run `morrow target list` for native targets or use a MorrowVM runtime target such as linux-x86_64"
            );
            return ExitCode::from(2);
        };
        let output = output.unwrap_or_else(|| {
            let stem = morrow_native::output_name(Path::new(&path));
            PathBuf::from(stem)
        });
        let options = morrow_native::BuildOptions {
            output: output.clone(),
            optimize,
            target: native_target,
            cc: cc.clone(),
            emit_c: emit_c.clone(),
            assets,
        };
        let (native_modules, libraries) =
            match loaded_modules.native_modules_for_target(&options.target) {
                Ok(modules) => modules,
                Err(error) => {
                    eprintln!("morrow build: {error}");
                    return ExitCode::from(1);
                }
            };
        return match morrow_native::build_with_modules(
            &analysis.program,
            &analysis.types,
            &options,
            &native_modules,
            &libraries,
        ) {
            Ok(report) => {
                println!(
                    "built native executable `{}` ({}, {}) with {} (C-library application: standalone native executable, not VM-fused)",
                    report.output.display(),
                    options.target.name,
                    optimize.flag(),
                    report.compiler
                );
                if let Some(c_source) = &report.c_source {
                    println!("kept C source at `{}`", c_source.display());
                }
                ExitCode::SUCCESS
            }
            Err(morrow_native::NativeError::Diagnostics(diagnostics)) => {
                eprint!("{}", render_all(&path, &source, &diagnostics));
                ExitCode::from(1)
            }
            Err(error) => {
                eprintln!("morrow build: {error}");
                ExitCode::from(1)
            }
        };
    }

    let legacy_host_fused =
        target_names.is_empty() || (target_names.len() == 1 && target_names[0] == "host");
    if mode == BuildMode::Fused && !legacy_host_fused {
        // Validate every requested target before compiling or downloading.
        let selected = match runtime::expand_runtime_targets(&target_names) {
            Ok(targets) => targets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(2);
            }
        };
        let assets = match collect_assets(&asset_files, &asset_directories) {
            Ok(assets) => assets,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(1);
            }
        };
        let payload = match bytecode_image_with_modules(
            &path,
            source.len(),
            &analysis.program,
            &analysis.types,
            &analysis.conversions,
            assets,
            loaded_modules.bytecode_modules(),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(1);
            }
        };
        let cache_root = registry::cache_root().join("runtimes");
        let options = runtime::RuntimeOptions::from_env(
            cache_root,
            offline,
            no_download,
            runtime_tag.as_deref(),
        );
        let mut manager = runtime::RuntimeManager::new(options);
        let app_name = runtime_app_name(Path::new(&path), project.as_deref());
        let multiple = selected.len() > 1;
        let mut failures = 0usize;
        for target in &selected {
            let output_path = fused_target_output_path(&output, target, multiple, &app_name);
            let result = (|| -> Result<usize, String> {
                let runtime_path = manager.executable_for(target)?;
                let bytes = fuse_runtime_executable(&runtime_path, target.id, &payload)?;
                if let Some(parent) = output_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|error| {
                            format!("cannot create `{}`: {error}", parent.display())
                        })?;
                    }
                }
                write_executable(&output_path, &bytes)?;
                Ok(bytes.len())
            })();
            match result {
                Ok(total_size) => {
                    println!(
                        "built fused executable for {} `{}` ({} total, prebuilt MorrowVM runtime + {} MPK payload, format {}.{})",
                        target.id,
                        output_path.display(),
                        human_size(total_size),
                        human_size(payload.len()),
                        morrow_bytecode::FORMAT_MAJOR,
                        morrow_bytecode::FORMAT_MINOR
                    );
                }
                Err(error) => {
                    eprintln!("morrow build: target {}: {error}", target.id);
                    failures += 1;
                }
            }
        }
        if failures > 0 {
            eprintln!(
                "morrow build: {failures} of {} targets failed",
                selected.len()
            );
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }

    if mode == BuildMode::Bytecode && uses_native_library {
        eprintln!("morrow build: bytecode images cannot call C functions through `use`; build a native executable with `morrow build` or use `morrow run`.");
        return ExitCode::from(2);
    }
    let assets = match collect_assets(&asset_files, &asset_directories) {
        Ok(assets) => assets,
        Err(error) => {
            eprintln!("morrow build: {error}");
            return ExitCode::from(1);
        }
    };
    let payload = match bytecode_image_with_modules(
        &path,
        source.len(),
        &analysis.program,
        &analysis.types,
        &analysis.conversions,
        assets,
        loaded_modules.bytecode_modules(),
    ) {
        Ok(payload) => payload,
        Err(error) => {
            eprintln!("morrow build: {error}");
            return ExitCode::from(1);
        }
    };
    let (output, description) = if mode == BuildMode::Bytecode {
        let output = output.unwrap_or_else(|| {
            let stem = morrow_native::output_name(Path::new(&path));
            PathBuf::from(format!("{stem}.mbc"))
        });
        (output, "bytecode image")
    } else {
        let output = output.unwrap_or_else(|| {
            let stem = morrow_native::output_name(Path::new(&path));
            PathBuf::from(stem)
        });
        (output, "fused executable")
    };
    let bytes = if mode == BuildMode::Bytecode {
        payload.clone()
    } else {
        match fuse_current_executable(&payload) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("morrow build: {error}");
                return ExitCode::from(1);
            }
        }
    };
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!(
                    "morrow build: cannot create `{}`: {error}",
                    parent.display()
                );
                return ExitCode::from(1);
            }
        }
    }
    if mode == BuildMode::Fused {
        if let Err(error) = write_executable(&output, &bytes) {
            eprintln!("morrow build: {error}");
            return ExitCode::from(1);
        }
    } else if let Err(error) = std::fs::write(&output, &bytes) {
        eprintln!("morrow build: cannot write `{}`: {error}", output.display());
        return ExitCode::from(1);
    }
    if mode == BuildMode::Fused {
        println!(
            "built fused executable `{}` ({} with symbols removed, {} payload)",
            output.display(),
            human_size(bytes.len()),
            human_size(payload.len())
        );
    } else {
        println!(
            "built {description} `{}` ({} payload, format {}.{})",
            output.display(),
            human_size(payload.len()),
            morrow_bytecode::FORMAT_MAJOR,
            morrow_bytecode::FORMAT_MINOR
        );
    }
    ExitCode::SUCCESS
}

fn command_vm(arguments: &[String]) -> ExitCode {
    let Some(path) = arguments.first() else {
        eprintln!("morrow vm: need a `.mbc` image or `.mpk` package");
        return ExitCode::from(2);
    };
    let is_package = Path::new(path).extension().and_then(|value| value.to_str()) == Some("mpk");
    let limit = morrow_bytecode::MAX_PAYLOAD + morrow_bytecode::HEADER_LEN;
    if !is_package {
        if let Ok(metadata) = std::fs::metadata(path) {
            if metadata.len() > limit as u64 {
                eprintln!(
                    "morrow vm: `{path}` is {} bytes, above the {}-byte image limit",
                    metadata.len(),
                    limit
                );
                return ExitCode::from(1);
            }
        }
    }
    let image = if is_package {
        let reader = match PackageReader::open(Path::new(path)) {
            Ok(reader) => reader,
            Err(error) => {
                eprintln!("morrow vm: cannot open package `{path}`: {error}");
                return ExitCode::from(1);
            }
        };
        if let Err(error) = reader.validate() {
            eprintln!("morrow vm: package `{path}` failed verification: {error}");
            return ExitCode::from(1);
        }
        match reader.read("bytecode/main.mbc") {
            Ok(image) => image,
            Err(error) => {
                eprintln!("morrow vm: cannot read `bytecode/main.mbc`: {error}");
                return ExitCode::from(1);
            }
        }
    } else {
        match std::fs::read(path) {
            Ok(image) => image,
            Err(error) => {
                eprintln!("morrow vm: cannot read `{path}`: {error}");
                return ExitCode::from(2);
            }
        }
    };
    let mut args = Vec::new();
    for argument in &arguments[1..] {
        if argument == "--" && args.is_empty() {
            continue;
        }
        args.push(argument.clone());
    }
    run_image(&image, args)
}

fn command_target(arguments: &[String]) -> ExitCode {
    match arguments.first().map(String::as_str) {
        None | Some("list") => {
            print!("{}", morrow_native::target::describe());
            print!("{}", runtime::describe_runtime_targets());
            ExitCode::SUCCESS
        }
        Some("show") => {
            let Some(name) = arguments.get(1) else {
                eprintln!("morrow target show: need a target name");
                return ExitCode::from(2);
            };
            if let Some(target) = morrow_native::resolve(name) {
                println!("target:     {}", target.name);
                println!("triple:     {}", target.triple);
                println!("arch:       {}", target.architecture);
                println!("os:         {}", target.os);
                println!("note:       {}", target.note);
                println!("compiler:   {}", target.cc_env());
                match morrow_native::find_compiler(&target, None) {
                    Some(compiler) => println!("available:  {}", compiler.description),
                    None => println!("available:  no (install a cross compiler or pass --cc)"),
                }
                return ExitCode::SUCCESS;
            }
            let Some(target) = runtime::resolve_runtime_target(name) else {
                eprintln!("morrow target show: unknown target `{name}`; use `morrow target list`");
                return ExitCode::from(2);
            };
            println!("target:     {}", target.id);
            println!("kind:       MorrowVM runtime target");
            println!("os:         {}", target.platform);
            println!("arch:       {}", target.arch);
            println!("archive:    {}", target.archive);
            println!("executable: {}", target.executable);
            println!(
                "native:     {}",
                runtime::native_target_for_runtime(target.id).unwrap_or("none")
            );
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("morrow target: unknown subcommand `{other}` (try `list`)");
            ExitCode::from(2)
        }
    }
}

fn command_check(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow check: {error}");
            return ExitCode::from(2);
        }
    };
    let (source, analysis, _loaded_modules) = match load(&path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    if !analysis.diagnostics.is_empty() || analysis.has_errors() {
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
    let (source, analysis, loaded_modules) = match load(&path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    let outcomes = execute_tests_with_modules(
        &analysis.program,
        &analysis.types,
        &analysis.conversions,
        loaded_modules.runtime,
    );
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

fn command_audit(arguments: &[String]) -> ExitCode {
    let path = match resolve_main_path(arguments.first().map(String::as_str)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("morrow audit: {error}");
            return ExitCode::from(2);
        }
    };
    let (source, analysis, _loaded_modules) = match load(&path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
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

fn usage(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(2)
}
