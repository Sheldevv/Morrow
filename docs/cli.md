# Command reference

Every command is a subcommand of `morrow`. Run `morrow help` for the short
list, `morrow pkg --help` for package commands and `morrow toolchain --help`
for toolchains. Exit codes: `0` success, `1` compile/runtime/operation failure,
`2` usage error.

## Common commands

```bash
morrow new NAME [--lib|--native-library|--toolchain]
morrow init
morrow run [FILE] [ARGS...]        # check and interpret (default src/main.morrow)
morrow check [FILE]                # parse and type-check only
morrow test [FILE]                 # run every @test function
morrow build [FILE] [options]      # native executable (default)
morrow build --bytecode [FILE]     # portable .mbc image
morrow build --fused [FILE]        # one self-contained executable
morrow vm FILE|PKG [ARGS...]       # run an image or a package
morrow clean                       # report that there is no build cache
morrow doc [FILE] [--json]         # print the public API or a .mh header
morrow doc --from-header FILE      # render a header without source
morrow audit [FILE]                # list capabilities and unsafe blocks
morrow target list                 # native targets and compilers
morrow target show NAME            # details for one target
morrow version                     # print the version
morrow lsp                         # language server on stdin/stdout
```

`morrow doc --json FILE` prints a machine-readable `.mh` header.

`morrow run`, `morrow vm` and fused executables inherit standard input and
flush pending output before `input()` or `readLine()` waits, so interactive
programs work in a terminal and with pipes. Use `morrow run app.morrow <
input.txt` or `printf 'Ada\n' | ...`. See [io.md](io.md) for the `std.io`
functions and stream capabilities.

Not implemented yet: `fmt`, `lint` and `repl`. They print a message and exit 2.

## Project organization and imports

`morrow check`, `morrow run`, `morrow test` and `morrow lsp` follow
`[language] oop_mode` in `morrow.toml` (`project`, `file` or `hybrid`; default
`hybrid`). They load direct dependencies and all project source files under
`src/`, resolve logical `package` declarations and check imports with the same
module loader. See [modules.md](modules.md) for the full rules.

```morrow
package game

import game.entities as entities   // namespace alias
import game.entities.*             // package contents
import entities.{player, enemy}    // file imports (file mode)

fn main() {
    let p = entities.Player { health: 10 }
    print(p.health)
}
```

`use` and `import` are synonyms. Selected declarations
(`import game.entities.Player`), braces, per-item aliases and globs work in one
resolver. `morrow lsp` uses the same project loader and reloads when
`morrow.toml` or a project `.morrow` source changes.

The dependency API surface is built from Morrow source, `.mh` headers or C
header declarations (types, constants, function signatures, parameters and
attached comments). Path dependencies are read from their directory; `.mpk`
packages come from `.morrow/packages`, the shared cache, or the registry, which
is queried and cached on demand.

Native `morrow build` compiles imported library modules and links packaged C
libraries (headers and the library for the target platform). Bytecode builds
embed pure-Morrow library modules; they refuse modules that bind C functions,
because the VM cannot call C. For a C-library program, `morrow build --fused`
builds a standalone native executable with the same sources and assets. When a
program imports a C library, `morrow run` builds a native executable in a
temporary folder, runs it and removes the folder. `morrow run --native` and
`morrow run --bytecode` force a mode; `--release`, `--opt`, `--cc` and
`--target` customize the temporary native build. See [libraries.md](libraries.md).

## Build options

| Option | Meaning |
|---|---|
| `-o, --output PATH` | write the artifact here |
| `--release` | same as `-O2` |
| `-O0 -O1 -O2 -O3 -Os -Oz` | optimisation level (default `-O0`) |
| `--target NAME` | native target from `morrow target list` |
| `--toolchain NAME[@VERSION]` | use an installed toolchain for this build or run |
| `--cc PATH` | C compiler for the native backend |
| `--emit-c PATH` | keep the generated C source |
| `--asset PATH` | embed one asset (repeatable; native, fused or bytecode) |
| `--assets DIR` | embed a directory (repeatable; native, fused or bytecode) |

Native builds embed assets and extract them to a temporary folder at startup,
so the executable does not need the asset folder beside it. Bytecode images
expose assets through the `Assets` capability. Bytecode is target independent,
so `--target` and `--cc` apply to native builds only. A native build needs a C11
compiler. It writes nothing when it refuses a construct with `N001`.

`--toolchain` on `morrow build` applies to native builds and calls the
toolchain's compiler. On `morrow run` it calls the toolchain's VM with a
temporary `.mbc` image. Without the flag, a `[toolchain] use` pin in
`morrow.toml` is used if present and granted.

## Project syntax settings

`morrow.toml` may set the default leniency profile and individual rules for the
project:

```toml
[syntax]
leniency = "slight"

[syntax.rules]
implicit_casts = true
dynamic_values = false
recoverable_errors = "explicit"
```

The built-in default remains `strict`. `morrow run`, `check`, `test`, `build`,
`test` packages and `doc` load these settings. A file can override them with
`@file:leniency("slight")`; functions, declarations, blocks and statements can
override narrower scopes with the same attribute family. The native direct
build refuses non-strict programs with `N001`; use `morrow run`,
`morrow build --fused` or `morrow build --bytecode`. See
[leniency.md](leniency.md) for every profile, conversion rule and the
`isolate` boundary.

## Packages and registries

The namespace form is `morrow pkg <command>`. Top-level aliases `add`, `remove`,
`install`, `update`, `publish` and `search` call the same implementation.

```text
morrow pkg search [TEXT] [--kind K] [--category C] [--owner U] [--json]
morrow pkg info NAME[@VERSION] [--json]
morrow pkg download NAME[@VERSION] [-o PATH]
morrow pkg install [DIR] [--offline] [--registry URL|DIR]
morrow pkg add NAME[@VERSION] [--dev] [--version V] [--registry URL|DIR]
morrow pkg add --path DIR [--dev]
morrow pkg add --git URL [--rev R | --tag T | --branch B] [--dev]
morrow pkg remove NAME [--dev]
morrow pkg update [--registry URL|DIR]
morrow pkg tree [--json]
morrow pkg publish [DIR] [--dry-run] [--sign KEYFILE] [--token TOKEN] [--registry URL|DIR]
morrow pkg verify FILE [--signature FILE] [--public-key HEX]
morrow pkg keygen [-o morrow.key]
morrow pkg sign FILE --key KEYFILE [-o FILE]
morrow pkg yank NAME@VERSION --reason TEXT
morrow pkg owners NAME [--add USER | --remove USER]
morrow pkg report NAME[@VERSION] --message TEXT
morrow pkg register --username U --password P [--email E] [--registry URL|DIR]
morrow pkg login --username U --password P [--registry URL|DIR]
morrow pkg login --token TOKEN [--registry URL|DIR]
morrow pkg logout
morrow pkg whoami [--json]
morrow pkg token create --username U --password P [--label L]
morrow pkg token revoke ID
```

Common options:

- `--registry URL|DIR` selects a local registry directory or an `http(s)`
  registry URL for that command. Order: `--registry`, `MORROW_REGISTRY`, then
  the saved default registry.
- `--token TOKEN` selects a bearer token. Order: `--token`, `MORROW_TOKEN`,
  then the saved login for the registry.
- `--json` is supported by `search`, `info`, `tree`, `whoami` and some error
  paths. Other commands print human-readable summaries.
- `--offline` makes `install` use only the lockfile, project cache, shared
  package cache and git cache.

The older top-level commands `morrow package [DIR]`, `morrow inspect PKG
[--list] [--verify]`, `morrow add`, `morrow remove`, `morrow install`, `morrow
update`, `morrow publish`, `morrow search` remain available.

See [packages.md](packages.md) for manifest syntax, the lockfile, signatures and
dependency rules.

### Registry server

```bash
morrow registry serve [--root DIR] [--bind ADDR] [--website DIR]
```

Defaults: root `.morrow-registry`, bind `127.0.0.1:8787`, website `website`
when `website/index.html` exists. One process serves the API under `/api/v1`
and the static website at `/`. See [registry.md](registry.md).

## Toolchains

```text
morrow toolchain install SRC [--project] [--force] [--registry URL|DIR]
morrow toolchain list [--json]
morrow toolchain info NAME[@VERSION] [--json]
morrow toolchain use NAME[@VERSION]
morrow toolchain use --clear
morrow toolchain remove NAME [--project]
morrow toolchain help
```

`SRC` is a toolchain directory, an `.mpk` file, or a package name on the
selected registry (`name` or `name@version`). Install never executes a
component. `use` writes a `[toolchain] use = "name@version"` pin in the current
project's `morrow.toml`. See [toolchains.md](toolchains.md).

## Plugins

```text
morrow plugin list
morrow plugin install DIR|FILE.mpk [--force]
morrow plugin remove NAME
morrow plugin info NAME
```

An installed plugin adds a top-level command `morrow <name>`. The CLI checks
the plugin API version and every declared permission before it starts the
plugin. Permission checks are CLI policy, not an operating-system sandbox.
Installation copies files and never runs the plugin. See [plugins.md](plugins.md).

## Environment variables

| Variable | Effect |
|---|---|
| `MORROW_HOME` | Base directory for user config (`config.toml`), user toolchains and the cache (`cache/`) |
| `MORROW_REGISTRY` | Default registry URL or directory when `--registry` is absent |
| `MORROW_TOKEN` | Bearer token when `--token` is absent |
| `MORROW_PLUGIN_HOME` | Extra plugin directories (path list) |
| `MORROW_TOOLCHAIN_HOME` | Extra toolchain directories (path list) |
| `MORROW_TOOLCHAIN_ACTIVE` | Set for running toolchain components; prevents auto-selecting the pinned toolchain again |
| `MORROW_CC_<TARGET>` | C compiler for a native target |
| `MORROW_TOOLCHAIN`, `MORROW_TOOLCHAIN_VERSION`, `MORROW_TOOLCHAIN_KIND`, `MORROW_TOOLCHAIN_DIR`, `MORROW_TOOLCHAIN_COMPONENT`, `MORROW_PERMISSIONS` | Passed to toolchain components |

## Output and file locations

- A native build writes the executable where `-o` says, or next to the source.
- A bytecode build writes `<source>.mbc` unless `-o` is given.
- A fused build writes an executable with the source name unless `-o` is given.
- `morrow package` writes `<name>-<version>.mpk` in the project directory unless
  `--out` says otherwise.
- Installed dependencies go to `.morrow/packages/<name>.mpk`; the lockfile is
  `morrow.lock`; project toolchains go to `.morrow/toolchains/`.
- User config is `<morrow home>/config.toml`; shared caches are under the
  platform cache directory (see [installation](installation.md)).

`morrow build --fused` reports the total size and the payload size. See
[spec/25](../spec/25-execution-models.md) for the image format and the limits.
