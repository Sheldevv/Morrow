# 15 — Toolchain and developer experience

Status: **normative** for the CLI surface and the diagnostic contract;
**design sketch** for editor and profiler integration.

## 15.1 One binary

Every tool is a subcommand of `morrow`. There is no separate package manager,
formatter, linter, test runner, doc generator or REPL to install, version and
keep in sync.

```text
morrow new <name> [--lib|--bin|--wasm|--plugin]
morrow init
morrow run [file|package] [ARGS...]
morrow build [FILE] [--release] [--target T] [-O0..-Oz] [--cc PATH]
morrow build --bytecode [FILE] [-o IMAGE] [--asset F | --assets DIR]
morrow build --fused [FILE] [-o APP] [--asset F | --assets DIR]
morrow vm IMAGE [ARGS...]
morrow target [list|show T]
morrow check [--all-targets] [--abi]
morrow test [--deterministic] [--seed N] [--all-targets] [--doc]
morrow bench [--baseline file]
morrow fmt [--check] [--style braces|indent]
morrow lint [--deny warnings] [--fix]
morrow fix [--edition 2030] [--apply]
morrow doc [--open] [--check-links]
morrow verify [--json]
morrow audit [--caps|--unsafe|--native|--trust|--full]
morrow deps [tree|why <pkg>|outdated|update|vendor]
morrow lock [--check|--upgrade]
morrow package [DIR] [--out FILE] [--store]
morrow inspect PKG [--list|--verify]
morrow add [--dev] NAME|--path DIR [--registry DIR]
morrow remove [--dev] NAME
morrow install [DIR]
morrow publish [--dry-run] [DIR] [--registry DIR]
morrow search TEXT [--registry DIR]
morrow plugin [list|install|remove|info]
morrow repl
morrow explain <code|topic>
morrow expand [--derive|--comptime]
morrow inspect [--symbols|--sections|--sizes|--version]
morrow profile [cpu|alloc|tasks|gpu]
morrow bindgen c|cpp --header H --out F
morrow semver-check <old.morrowi> <new.morrowi>
morrow cross <target>
morrow doctor
morrow target list
morrow compiler [install|list|default] <version>
```

**T-1.** Every command supports `--message-format=json` with stable schema and
`--timings` where it makes sense. CI needs machine output; humans need colour and
care; one command serves both.

**T-2.** Exit codes are stable: `0` success, `1` user error, `2` usage error,
`3` internal error (with a bug-report link and a compressed trace), `124` timeout.
Scripts can rely on them.

## 15.2 Start-up experience

```bash
$ morrow new hello
  create hello/morrow.toml
  create hello/src/main.morrow
  create hello/.gitignore
  hint: cd hello && morrow run

$ morrow run
Hello, world!
```

`morrow new` writes a working program, a manifest with no dependencies, a test
file with one test, and a CI template. The first build is fast because the
standard library is precompiled for the host profile. There is no configuration
to write, no toolchain to download, and no `build.rs` equivalent.

## 15.3 Language server

The LSP is a thin wrapper over the compiler's query system, so it never has a
second implementation of any rule.

| Feature | Behaviour |
|---|---|
| Completion | context-aware, ranked; shows effects and capability parameters for functions |
| Hover | full type, inferred return type, effects, capability requirements, contract summary |
| Go to definition / references | across packages, including derives and generated items |
| Rename | all references, including doc links and derive-generated code; refuses on name collisions |
| Inlay hints | inferred return types; the view insertion at a call (`&people`); effect introduction (`alloc`); region label of an elided view |
| Code actions | insert `&`/`mut`, add `throws`, add manifest capability, convert `dyn` to generic, extract function, add missing match arms, apply fix-its |
| Diagnostics | same rendering as the CLI, incremental, never on a stale file |
| Format on save | the one formatter, no plugin |
| Structure | modules, types, traits, tests; breadcrumb by module path |
| Semantic tokens | the editor highlights `mut` as a *type modifier*, not a keyword shadow |

**T-3.** The server MUST answer hover and completion within 50 ms on a 100k-line
project after the first index (design target). This is the main reason for the
query architecture and the "no global inference" rule.

**Status in the reference toolchain (v0.4).** `morrow lsp` implements
diagnostics, completion, hover, signature help, go-to-definition, document
symbols, inlay hints and semantic tokens for one file. The compiler still
compiles one file, so cross-package definition, references, indexing and
incremental updates are design-only. Rename, code actions, format-on-save and
the effect and capability parts of hover are not implemented; there is no
formatter yet. The advertised table above remains the design target, not a claim
about this release. See `IMPLEMENTATION_STATUS.md` and `docs/editors.md`.

## 15.4 What a good error looks like

These renderings are normative for tone and structure. They are checked by tests
that assert the full text, so improving them is a reviewed change, not an
accident.

### Ownership: use after move

```text
error[M1001]: use of moved value `config`
  --> src/server.morrow:42:18
   |
31 |     let config = Config.load("app.toml")?
   |         ------ this value is owned by `config`
...
38 |     apply(config)
   |           ------ value moved here, into `apply`
...
42 |     print("port: {config.port}")
   |                     ^^^^^^ value used here, after the move
   |
   = note: `Config` contains a `File`, so it cannot be copied implicitly.
   = help: `apply` only reads the configuration; take it as a read view:
   |
   help: change the parameter type in `apply`
   |
28 | fn apply(config: &Config) {
   |                  ^
   = help: or, if `apply` must consume it, move the print before line 38.
```

The error names the concept (`moved`), shows both ends of the move, explains
*why* no copy was inserted, and gives two concrete edits, one of which is
machine-applicable.

### Regions: conflicting borrow

```text
error[M2010]: cannot borrow `scores` as write because it is also borrowed as read
  --> src/report.morrow:17:5
   |
15 |     let best = scores.max()
   |                ------ read borrow of `scores` starts here
16 |     let name = names[best.index]
17 |     scores.push(0)
   |     ^^^^^^ write borrow of `scores` here
   |
   = note: `best` still holds a read view into `scores` at line 17 (last used at
           line 18: `print("{best}: {name}")`).
   = help: copy the value out before mutating:
   |
   help: `max()` returns a view; copy the fields you need
   |
15 |     let best = scores.max().clone()
   |                            ++++++++
   = help: or move the `push` after the last use of `best`.
```

Note what is absent: no lifetime variables, no `'a`, no region names in the
common case. The user never wrote a region, so the error does not invent one.

### Capability: denied by policy

```text
error[F1002]: `Net` is not granted to this program
  --> src/main.morrow:1:10
   |
 1 | fn main(net: Net) {
   |          ^^^ this parameter asks for network access
   |
   = note: the default capability set grants filesystem access to the current
           directory but not the network.
   = help: add the grant to `morrow.toml`:
   |
   help: morrow.toml
   |
 3 | [capabilities]
 4 | grant = ["net:connect:api.example.com:443"]
   |          ++++++++++++++++++++++++++++++++++++
   = note: `morrow audit --caps` lists every capability this program requests.
```

### Cost: dynamic dispatch where a generic was meant

```text
warning[T2011]: `dyn Shape` uses an indirect call in a hot function
  --> src/render.morrow:9:22
   |
 9 | fn areaAll(shapes: &[dyn Shape]) -> Float {
   |                    ^^^^^^^^^^ dynamic dispatch: one vtable call per element
   |
   = note: `dyn` costs two pointers per value and one indirect call per method.
   = help: if the set of shapes is known at the call site, make it generic:
   |
   help: fn areaAll<S: Shape>(shapes: &[S]) -> Float
   |
   = help: if the set is genuinely open (plugins, user types), keep `dyn` and
           ignore this warning with `@allow(dyn-in-hot-path)`.
   = note: run `morrow explain dyn` for the full cost model.
```

### Principles behind the renderings

1. **The first line is a sentence about the program**, not about the compiler.
2. **Every span is labelled with a role** ("moved here", "read borrow starts
   here"), never just underlined.
3. **The fix is shown as code, in place**, and marked applicable when it is
   mechanically safe.
4. **The explanation is one paragraph**, not a lecture, and links to
   `morrow explain` for the long version.
5. **No internal identifiers, no hashes, no compiler type names**
   ([09 C-13](09-compiler.md#99-diagnostics)).
6. **Colour is never the only signal**; the caret and the label carry the meaning
   in monochrome and in JSON.

## 15.5 Debugger

```bash
morrow run --debug
morrow run --debug --deterministic --seed 42 --record replay.mrrd
morrow replay replay.mrrd        # step through the exact interleaving
```

- DWARF 5 with source maps that include macro/derive expansion, so a breakpoint in
  a `@derive`-generated impl can be set from the user's source.
- **Task-aware**: the debugger shows the task tree (scope → tasks), each task's
  stack, and a timeline of suspensions and cancellations.
- **Deterministic replay** is the flagship: a failed concurrent test can be
  replayed instruction-for-instruction, because the scheduler is seeded and
  single-threaded in deterministic mode.
- **Data views** understand `List`, `Map`, `Text`, `Shared<T>` (shows the graph and
  reachability), `Rc` (shows the count), `Region` (shows allocation size).
- **Unsafe step-through**: with `--verify=aliasing`, a violation aborts with a
  stack trace pointing at the offending `unsafe` block and its `SAFETY:` comment.
- Time-travel debugging is explicitly not promised in v1;
  `morrow profile tasks` covers most of the need.

## 15.6 Profiling and inspection

| Command | Answers |
|---|---|
| `morrow profile cpu` | sampling profile with inlined frames and source lines |
| `morrow profile alloc` | allocation sites, live heap, region sizes, GC pauses |
| `morrow profile tasks` | task timeline, blocking, cancellation, channel pressure |
| `morrow profile gpu` | kernel times and transfers (when `Gpu` is used) |
| `morrow inspect --sizes` | binary size by crate, function and generic instantiation |
| `morrow inspect --symbols` | runtime components linked (asserts [10 R-1](10-runtime.md#101-the-runtime-is-a-menu)) |
| `morrow explain --cost` | annotates a function with the cost class of each operation |
| `morrow build --timings` | per-query, per-crate compile time; top comptime obligations |

**T-4.** `--explain=cost` is an *explanation*, not a promise: it reports the
compiler's static analysis (which allocations are elided, which calls are
devirtualised, which bounds checks are removed). It is versioned and tested
against the generated code so it cannot drift from reality without failing CI.

## 15.7 Documentation

```bash
morrow doc --open
morrow doc --check-links
```

- Rendered from `///` comments with Markdown, code blocks type-checked and run.
- Every item page shows: signature with effects and capabilities, contracts,
  examples, "used by", "implemented by", and the `unsafe` status.
- Search is local and fast (a prebuilt index shipped with the docs); no network.
- `morrow doc --json` emits a stable schema for third-party doc sites.
- The standard library docs include a **cost badge** per function
  (`free`, `alloc`, `block`, `suspend`) and a **capability badge** (`Fs`, `Net`).

## 15.8 REPL and scripting

```text
$ morrow repl
morrow 0.1.0 (app profile, deterministic off)
> let xs = [1, 2, 3]
> xs.map(|x| x * 2)
[2, 4, 6] : List<Int>
> :type xs
List<Int>
> :effects xs.sort()
pure, alloc
```

- The REPL uses the JIT backend, keeps state in a session `Region`, and shows
  types and effects on every expression.
- A single `.morrow` file runs with `morrow run file.morrow` and gets the default
  capability set; `--profile script` enables `Any` and faster startup.
- Scripts can declare a shebang and take arguments (`Args`).

## 15.9 Testing

```morrow
@test
fn parsesEmpty() {
    expect(Parser.parse("").isOk())
}

@test(property, samples: 1000)
fn roundTrip(value: Json) {
    expect(json.decode(json.encode(value)?, Json)? == value)
}

@test(concurrent, seed: 42)
fn noLostMessages() {
    // run under the deterministic scheduler
}
```

- `morrow test` runs unit, integration (`tests/`), doc and property tests;
  `--deterministic` runs the concurrent ones with a seed, and on failure prints
  the seed and a replay command.
- Snapshot tests (`expectSnapshot`) store expected output next to the test and
  diff on change.
- Coverage (`--coverage`) is line and region based, and reports which `unsafe`
  blocks were exercised.
- `morrow bench` uses a built-in harness with warmup, statistical comparison
  against a baseline, and a machine-readable result; it refuses to compare across
  different CPU models without `--force`.

## 15.10 Compiler version management

```bash
morrow compiler install 0.4.2
morrow compiler default 0.4.2
cat morrow-toolchain.toml     # pin the compiler for a project
```

A project can pin its compiler version; `morrow doctor` verifies that the pinned
version is installed, that the target sysroot exists, and that the runtime crates
match the compiler. Mismatches are hard errors, not warnings, because mixing
runtime and compiler versions is the kind of bug that produces unexplainable
crashes.

## 15.11 Accessibility and internationalisation

- Diagnostics are plain text with optional colour, and the message text is
  translatable (the code and spans are not). `morrow explain` pages are versioned
  per compiler release.
- All tooling works without a GUI, over SSH, and in a pipe.
- The docs meet WCAG AA contrast in both themes; the generated HTML has no
  JavaScript requirement for reading.

## 15.12 What the toolchain refuses to be

- The compiler, formatter and language semantics are closed. Plugins are separate
  executables that add commands and targets through the bounded contract in
  [26 §26.6](26-ecosystem.md#266-cli-plugins); they cannot change parsing,
  checking, code generation or formatting.
- No configuration for style beyond the two syntaxes and line width. A formatter
  with options is a formatter that produces diffs across teams.
- No network access during build, test, doc or lint unless a generator was
  explicitly granted it.
- No telemetry, ever, at any level, including crash reports: `morrow doctor
  --report` prints a file that the user chooses to send.

## 15.13 Execution models in the CLI

Implemented today: `new`, `init`, `run`, `build`, `vm`, `target`, `check`,
`test`, `doc`, `audit`, `package`, `inspect`, `add`, `remove`, `install`,
`update`, `publish`, `search`, `plugin` and `clean`. `fmt`, `lint` and `repl`
print that they are not implemented and exit 2. `doc` emits Markdown or a JSON
`.mh` header. `new` accepts `--lib`, `--native-library` and `--toolchain` to
create the four project kinds.

```bash
morrow run app.morrow one two          # interpret, with program arguments
morrow build app.morrow -O2 -o app     # native executable
morrow build --bytecode app.morrow -o app.mbc
morrow vm app.mbc one two              # portable image in the VM
morrow build --fused app.morrow --assets assets -o app
morrow build --fused --target linux-x86_64 app.morrow
morrow build --fused --target all app.morrow -o dist
morrow target list                     # native and MorrowVM targets on this machine

morrow package .                       # build <name>-<version>.mpk
morrow inspect app.mpk --list --verify # validate and list entries
morrow add --path ../graphics          # local dependency
morrow install                         # cache local dependencies and write lockfile
morrow doc --json src/main.morrow      # machine-readable API header
morrow plugin install ../morrow-wasm   # copy only; no execution on install
morrow wasm build                      # plugin command after permission grant
```

`morrow build` exits 1 on a compile error or a native refusal (`N001`), 2 on a
usage error, and 0 on success. A refused native build writes no output. A fused
build embeds assets behind the same image format used by `--bytecode`; the
`Assets` capability is read-only and cannot see the filesystem. `--fused
--target NAME` (repeatable) and `--target all` fuse the MPK image with prebuilt

official `morrowvm-*` runtimes; pure-Morrow target builds need no C compiler,
validate all targets before compiling source, report each target, and continue
other targets after a failure. They verify release checksums, extract safely,
cache under `<cache>/runtimes/<tag>/<target>/`, and support `--offline`,
`--no-download` and `--runtime-tag`. Foreign runtimes are never executed or
stripped. A fused build reports the total size and the payload size; host-target
fusion removes host debug information before it appends the payload. Do not run
`strip` or `upx` on a finished program: those tools rewrite the file from its
sections and delete the payload, and the program then reports the missing
payload and exits 1. See [25](25-execution-models.md) for the formats, target
table and limits.
