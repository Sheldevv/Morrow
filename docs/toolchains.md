# Toolchains

A toolchain is a declarative package that provides a compiler, a MorrowVM
implementation, a linker, an assembler, an SDK, or any combination of these.
Toolchains use the same `.mpk` format and registry as other packages.

Toolchains are separate from [CLI plugins](plugins.md): a plugin adds commands
to the `morrow` CLI, while a toolchain provides build and run components that
`morrow build` and `morrow run` select.

## Manifest

A toolchain project has `morrow.toml` with `kind = "toolchain"` and a
`toolchain.toml` at its root:

```toml
[toolchain]
name = "custom"
version = "0.1.0"
kind = "native"              # morrow | native | script | hybrid
description = "Example toolchain"
hosts = ["linux", "x86_64-linux-gnu"]
targets = ["x86_64-linux-gnu"]
permissions = ["execute", "project-read"]

[compiler]
kind = "native"
command = "bin/compiler.sh"
args = ["--fast"]

[vm]
kind = "native"
command = "bin/vm.sh"

[linker]
kind = "script"
command = "tools/link.py"
args = []

[assembler]
kind = "native"
command = "bin/as"

[sdk]
name = "custom-sdk"
version = "0.1.0"
```

Create a skeleton with:

```bash
morrow new --toolchain custom
```

Rules:

- `name` and `version` are required. `kind` must be `morrow`, `native`,
  `script` or `hybrid`. The value describes the toolchain overall; each
  component also has its own `kind` of `morrow`, `native` or `script`.
- A component table has `kind`, `command` and an optional `args` array.
  `command` is relative to the toolchain root and must stay inside it.
- `hosts` and `targets` accept target names (`x86_64-linux-gnu`), triples
  (`x86_64-unknown-linux-gnu`), `arch-os` (`x86_64-linux`), an OS name, or
  `*` / `any`. An empty list means any host or target.
- `permissions` lists what running the toolchain requires. Supported names are
  `execute`, `project-read`, `project-write`, `env` and `network`.
  `execute` is mandatory to run any component.
- A toolchain does not need every component. A VM-only or compiler-only
  toolchain is valid, and environments can mix components from different
  toolchains through explicit flags.

## Implementation kinds

| Kind | How a component runs |
|---|---|
| `morrow` | The component command is a `.morrow` file. It runs through the built-in Morrow interpreter. |
| `native` | The command is an executable file (or script with a shebang) started directly. |
| `script` | The command is run through a supported interpreter: `.py` with `python3`, `.js`/`.mjs` with `node`, `.sh` with `sh`, `.ps1` with `powershell` (or `pwsh`). |

Environment passed to components:

- `MORROW_TOOLCHAIN`, `MORROW_TOOLCHAIN_VERSION`, `MORROW_TOOLCHAIN_KIND`,
  `MORROW_TOOLCHAIN_DIR`, `MORROW_TOOLCHAIN_COMPONENT`
- `MORROW_TOOLCHAIN_ACTIVE` (`name@version`): set while a component runs. When
  it is present, a nested `morrow build` or `morrow run` does not auto-select
  the project's pinned toolchain again. This prevents wrapper compilers from
  recursing. An explicit `--toolchain` flag still selects a toolchain.
- `MORROW_PERMISSIONS`: comma-separated granted permissions
- `MORROW_HOME`

## Component contracts

- **Compiler**: `morrow build` calls the compiler with
  `<source> -o <output> --target <target>` plus any `args` from
  `toolchain.toml`. The working directory is the project root. The compiler
  must create `<output>` and exit 0. `morrow build --toolchain NAME` uses the
  native build path; bytecode and fused builds do not call a toolchain
  compiler.
- **VM**: `morrow run` compiles the program to a temporary `.mbc` image and
  calls the VM with `<image.mbc> [program args...]` plus configured `args`.
  The custom VM replaces the built-in MorrowVM for that run.
- **Linker and assembler**: declared and shown by `morrow toolchain info` and
  on toolchain package pages. The built-in native backend does not call them
  directly yet.

## Installation and selection

```bash
morrow toolchain install DIR_OR_MPK [--project] [--force]
morrow toolchain list [--json]
morrow toolchain info NAME[@VERSION] [--json]
morrow toolchain use NAME[@VERSION]      # pin in ./morrow.toml
morrow toolchain use --clear             # remove the pin
morrow toolchain remove NAME [--project]
```

Installation copies or safely extracts the toolchain into a store:

| Store | Location | Flag |
|---|---|---|
| Project | `<project>/.morrow/toolchains/<name>` | `--project` |
| User | `<morrow home>/toolchains/<name>` | default |
| Environment | directories in `MORROW_TOOLCHAIN_HOME` (path list) | read-only discovery |
| System | `/usr/local/share/morrow/toolchains`, `/usr/share/morrow/toolchains` | read-only discovery |

Discovery precedence is project, then user, then environment, then system. The
first toolchain with a given name shadows later ones. An installed `.mpk`
toolchain must contain `toolchain.toml` at the archive root. Installation never
runs a component. `--force` replaces an installed copy of the same name.

Selection order for `morrow build` and `morrow run`:

1. The `--toolchain NAME[@VERSION]` flag.
2. The project's pin: `[toolchain] use = "NAME[@VERSION]"` in `morrow.toml`.
3. The built-in interpreter or native backend.

A toolchain with no version in the reference selects the highest installed
version that supports the current host and target. If the pinned toolchain is
not installed, or lists the host or target as unsupported, the command fails
before any component runs.

## Permissions and grants

Declaring a permission in `toolchain.toml` is not enough to run it. The project
must grant the same permission in `morrow.toml`:

```toml
[toolchain]
use = "custom@0.1.0"
grant = ["execute", "project-read"]
```

If a permission declared by the toolchain is missing from `grant`, `morrow`
refuses to run any component and names the missing permission. Permissions are
checked by the CLI. They are not an operating-system sandbox: a native
component runs with the rights of the user who started `morrow`.

## Package, publish and share

A toolchain project uses the normal package commands:

```bash
morrow package .
morrow inspect custom-toolchain-0.1.0.mpk --list
morrow toolchain install ./custom-toolchain-0.1.0.mpk
morrow pkg publish . --sign publisher.key
morrow toolchain install custom-toolchain --registry https://registry.example.org
```

On a registry, toolchain packages are listed with `kind = "toolchain"`.
`GET /api/v1/packages/{name}` returns the parsed `toolchain.toml` as the
`toolchain` field, so the website can show hosts, targets, compilers, VM
components, SDKs, permissions and environment settings.

`morrow toolchain install NAME` looks for a toolchain package with that name
and installs the highest matching version from the selected registry.
