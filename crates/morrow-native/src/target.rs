//! Target descriptions and C toolchain discovery for the native backend.
//!
//! A target is a plain record: architecture, operating system, ABI and the
//! C compiler that can emit for it. There are no hidden `cfg` flags. `morrow
//! target list` prints this table, including which compilers this machine has.
//!
//! The direct native backend lowers to C11 and lets the system C compiler do
//! instruction selection, register allocation and optimisation. That choice
//! keeps the compiler small and auditable, gives every platform with a C
//! compiler a working backend, and still produces a normal machine-code
//! executable. It is not a claim that a C compiler is the final word on code
//! quality; see `ARCHITECTURE.md` for the roadmap.

use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    O0,
    O1,
    O2,
    O3,
    Os,
    Oz,
}

impl OptLevel {
    pub fn flag(self) -> &'static str {
        match self {
            OptLevel::O0 => "-O0",
            OptLevel::O1 => "-O1",
            OptLevel::O2 => "-O2",
            OptLevel::O3 => "-O3",
            OptLevel::Os => "-Os",
            OptLevel::Oz => "-Oz",
        }
    }

    pub fn parse(text: &str) -> Option<OptLevel> {
        match text {
            "0" | "O0" | "-O0" => Some(OptLevel::O0),
            "1" | "O1" | "-O1" => Some(OptLevel::O1),
            "2" | "O2" | "-O2" => Some(OptLevel::O2),
            "3" | "O3" | "-O3" => Some(OptLevel::O3),
            "s" | "S" | "Os" | "-Os" => Some(OptLevel::Os),
            "z" | "Z" | "Oz" | "-Oz" => Some(OptLevel::Oz),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub name: &'static str,
    pub triple: &'static str,
    pub architecture: &'static str,
    pub os: &'static str,
    pub note: &'static str,
}

impl Target {
    /// Environment variable that names the C compiler for this target.
    pub fn cc_env(&self) -> String {
        format!(
            "MORROW_CC_{}",
            self.name.to_uppercase().replace(['-', '.'], "_")
        )
    }
}

/// Known targets. The host entry is resolved at run time.
pub const TARGETS: &[Target] = &[
    Target {
        name: "x86_64-linux-gnu",
        triple: "x86_64-linux-gnu",
        architecture: "x86_64",
        os: "linux",
        note: "glibc, the usual Linux server target",
    },
    Target {
        name: "x86_64-linux-musl",
        triple: "x86_64-linux-musl",
        architecture: "x86_64",
        os: "linux",
        note: "static-friendly musl Linux",
    },
    Target {
        name: "aarch64-linux-gnu",
        triple: "aarch64-linux-gnu",
        architecture: "aarch64",
        os: "linux",
        note: "64-bit ARM Linux",
    },
    Target {
        name: "aarch64-linux-musl",
        triple: "aarch64-linux-musl",
        architecture: "aarch64",
        os: "linux",
        note: "64-bit ARM, static-friendly",
    },
    Target {
        name: "x86_64-windows-gnu",
        triple: "x86_64-w64-mingw32",
        architecture: "x86_64",
        os: "windows",
        note: "Windows through MinGW-w64",
    },
    Target {
        name: "aarch64-windows-gnu",
        triple: "aarch64-w64-mingw32",
        architecture: "aarch64",
        os: "windows",
        note: "Windows on ARM through MinGW-w64",
    },
    Target {
        name: "x86_64-macos",
        triple: "x86_64-apple-darwin",
        architecture: "x86_64",
        os: "macos",
        note: "Intel macOS; needs the Apple toolchain",
    },
    Target {
        name: "aarch64-macos",
        triple: "arm64-apple-darwin",
        architecture: "aarch64",
        os: "macos",
        note: "Apple silicon",
    },
    Target {
        name: "riscv64-linux-gnu",
        triple: "riscv64-linux-gnu",
        architecture: "riscv64",
        os: "linux",
        note: "64-bit RISC-V Linux",
    },
];

pub fn host_target() -> Target {
    let architecture = std::env::consts::ARCH;
    let os = std::env::consts::OS;
    let name = match (architecture, os) {
        ("x86_64", "linux") => "x86_64-linux-gnu",
        ("aarch64", "linux") => "aarch64-linux-gnu",
        ("x86_64", "macos") => "x86_64-macos",
        ("aarch64", "macos") => "aarch64-macos",
        ("x86_64", "windows") => "x86_64-windows-gnu",
        _ => "host",
    };
    TARGETS
        .iter()
        .find(|target| target.name == name)
        .cloned()
        .unwrap_or(Target {
            name: "host",
            triple: "host",
            architecture,
            os,
            note: "the machine that runs this compiler",
        })
}

/// Resolve `host` or a listed target name.
pub fn resolve(name: &str) -> Option<Target> {
    if name == "host" || name == "native" {
        return Some(host_target());
    }
    TARGETS
        .iter()
        .find(|target| target.name == name || target.triple == name)
        .cloned()
}

pub fn is_host(target: &Target) -> bool {
    target.name == host_target().name
}

/// A compiler invocation: the program plus leading arguments.
#[derive(Clone, Debug)]
pub struct Compiler {
    pub program: String,
    pub prefix: Vec<String>,
    pub description: String,
}

impl Compiler {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.prefix);
        command
    }
}

fn can_run(program: &str, prefix: &[String]) -> bool {
    let mut command = Command::new(program);
    command.args(prefix);
    command.arg("--version");
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Find a C compiler for a target. Explicit `--cc` wins, then the target's
/// environment variable, then the usual cross-compiler names, then the host
/// compiler for a host target.
pub fn find_compiler(target: &Target, explicit: Option<&str>) -> Option<Compiler> {
    if let Some(cc) = explicit {
        let compiler = Compiler {
            program: cc.to_string(),
            prefix: Vec::new(),
            description: format!("{cc} (chosen with --cc)"),
        };
        return if can_run(&compiler.program, &compiler.prefix) {
            Some(compiler)
        } else {
            None
        };
    }
    if let Ok(cc) = std::env::var(target.cc_env()) {
        let cc = cc.trim().to_string();
        if !cc.is_empty() {
            let compiler = Compiler {
                program: cc,
                prefix: Vec::new(),
                description: format!(
                    "{target_name} compiler from the environment",
                    target_name = target.cc_env()
                ),
            };
            if can_run(&compiler.program, &compiler.prefix) {
                return Some(compiler);
            }
        }
    }
    if !is_host(target) {
        let cross = format!("{}-gcc", target.triple);
        if can_run(&cross, &[]) {
            return Some(Compiler {
                program: cross.clone(),
                prefix: Vec::new(),
                description: format!("{cross} (cross compiler)"),
            });
        }
        let prefix = vec![format!("--target={}", target.triple)];
        if can_run("clang", &prefix) {
            return Some(Compiler {
                program: "clang".into(),
                prefix,
                description: format!("clang --target={}", target.triple),
            });
        }
        return None;
    }
    for candidate in ["cc", "gcc", "clang"] {
        if can_run(candidate, &[]) {
            return Some(Compiler {
                program: candidate.to_string(),
                prefix: Vec::new(),
                description: format!("{candidate} (host compiler)"),
            });
        }
    }
    None
}

/// A human-readable report for `morrow target list`.
pub fn describe() -> String {
    let host = host_target();
    let mut text = String::new();
    text.push_str(&format!(
        "host: {} ({}, {})\n",
        host.name, host.architecture, host.os
    ));
    text.push_str("target                  arch     os       compiler\n");
    for target in TARGETS {
        let compiler = find_compiler(target, None)
            .map(|compiler| compiler.description)
            .unwrap_or_else(|| "-".to_string());
        let marker = if target.name == host.name { "*" } else { " " };
        text.push_str(&format!(
            "{marker} {:<22} {:<8} {:<8} {compiler}\n",
            target.name, target.architecture, target.os
        ));
    }
    text.push_str(
        "\nSet MORROW_CC_<TARGET> (for example MORROW_CC_AARCH64_LINUX_GNU) or pass --cc PATH.\n",
    );
    text
}
