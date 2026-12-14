# Command reference

Every command is a subcommand of `morrow`. Run `morrow help` for the short
list. This page covers the commands that are implemented today.

## Programs

```bash
morrow run [FILE] [ARGS...]   # check and interpret (default src/main.morrow)
morrow check [FILE]           # parse and type-check only
morrow test [FILE]            # run every @test function
morrow audit [FILE]           # list capabilities and unsafe blocks
morrow doc [FILE]             # print the public API as Markdown
```

`morrow doc --json FILE` prints a machine-readable `.mh` header.
`morrow doc --from-header FILE` renders a header without the source.

## Builds

```bash
morrow build [FILE]                    # native executable
morrow build --bytecode [FILE]         # portable .mbc image
morrow build --fused [FILE]            # one self-contained executable
morrow vm FILE|PKG [ARGS...]           # run an image or a package
morrow target list                     # native targets and compilers
morrow target show NAME                # details for one target
```

Build options:

| Option | Meaning |
|---|---|
| `-o, --output PATH` | write the artifact here |
| `--release` | same as `-O2` |
| `-O0 -O1 -O2 -O3 -Os -Oz` | optimisation level (default `-O0`) |
| `--target NAME` | native target from `morrow target list` |
| `--cc PATH` | C compiler for the native backend |
| `--emit-c PATH` | keep the generated C source |
| `--asset PATH` | embed one asset (repeatable; fused or bytecode) |
| `--assets DIR` | embed a directory (repeatable; fused or bytecode) |

Native builds reject assets. Bytecode is target independent, so `--target` and
`--cc` apply to native builds only.

A native build needs a C11 compiler. It writes nothing when it refuses a
construct with `N001`.

## Packages

```bash
morrow package [DIR] [--out FILE] [--store]
morrow inspect PKG [--list] [--verify]
morrow add [--dev] NAME | --path DIR [--registry DIR]
morrow remove [--dev] NAME
morrow install [DIR]
morrow update
morrow publish [--dry-run] [DIR] [--registry DIR]
morrow search TEXT [--registry DIR]
```

`morrow package` writes `<name>-<version>.mpk` in the project directory.
`inspect --verify` checks every hash. `install` caches local dependencies in
`.morrow/packages/` and writes `morrow.lock`.

`publish` and `search` use a local registry directory. There is no hosted
registry and no network access. See
[spec/26](../spec/26-ecosystem.md) for the format.

## Plugins

```bash
morrow plugin list
morrow plugin install DIR|FILE.mpk [--force]
morrow plugin remove NAME
morrow plugin info NAME
```

An installed plugin adds commands. The CLI checks the plugin API version and
every declared permission before it starts the plugin. Permission checks are
CLI policy, not an operating-system sandbox. Installation copies files and
never runs the plugin.

## Other commands

```bash
morrow new NAME [--lib|--native-library|--toolchain]
morrow init
morrow clean
morrow version
```

`clean` reports that there is no build cache.

Not implemented yet: `fmt`, `lint` and `repl`. They print a message and exit 2.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | compile error, runtime failure or a refused native build |
| 2 | usage error |

## Output and file locations

- A native build writes the executable where `-o` says, or next to the source.
- A bytecode build writes `<source>.mbc`.
- A fused build writes an executable with the source name.
- Packages are written to the project root.

`morrow build --fused` reports the total size and the payload size. See
[spec/25](../spec/25-execution-models.md) for the image format and the limits.
