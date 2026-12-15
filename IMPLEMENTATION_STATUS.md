# Morrow implementation status

Version 0.4.0 — 14 December 2026.

This file is the honest account of what the repository does. The specification
in `spec/` describes the language; this implementation is the reference
toolchain. A feature is listed as **implemented** only when its syntax, type
checking and runtime behaviour work and a test or a current example executes it.
Parsing alone is not support.

## Four execution models

| Model | Command | Status | Evidence |
|---|---|---|---|
| Interpreter | `morrow run FILE [ARGS...]` | Implemented for the current language | 29 current programs; `cargo test --workspace` |
| Bytecode + VM | `morrow build --bytecode` then `morrow vm IMAGE\|PKG [ARGS...]` | Implemented; format `MBC1`, version 1.0; packages are verified and run from `bytecode/main.mbc` | Every runnable manifest program produces the same exact output as the interpreter (`bytecode_vm_matches_the_interpreter_for_every_manifest_program`); `package_command_builds_*` runs an archive through the VM |
| Native compiler | `morrow build FILE` | Implemented for a documented core; the rest is refused | `hello`, `fizzbuzz`, `functions`, `models` compare exactly with the interpreter; direct tests in `morrow-native` |
| Fused VM + image | `morrow build --fused FILE` | Implemented, with embedded assets and program arguments | `all_four_execution_models_print_the_same_output`, `fused_and_vm_programs_take_the_same_arguments_as_the_interpreter`, `fused_executable_embeds_assets` |

The four models share the lexer, parser, checker, diagnostics and runtime.
There is no second front end and no second error model.

## Ecosystem (v0.4)

| Area | Status | Evidence |
|---|---|---|
| `.mpk` container | Implemented: `MORROWPK` 1.0, manifest, index, SHA-256, DEFLATE, dedup, lazy entries | `cargo test -p morrow-package` (10 tests) |
| Package CLI | `package`, `inspect`, local `add`/`remove`/`install`, local `publish`/`search` | CLI tests `package_command_*`, `add_install_*`, `publish_and_search_*` |
| Project kinds | `application`, `library`, `native-library`, `toolchain` in `[package] kind`; libraries check without `main` | Library and application package tests; `check_library` unit path |
| Dependencies | Path and local-registry resolution, nested/extracted/hybrid, `morrow.lock`, cache in `.morrow/packages` | `package_dependencies_can_be_nested_or_extracted` (including hybrid), `update_refreshes_*`, `add_install_and_remove_*` |
| Headers/docs | JSON `.mh` headers, public `extend` methods, JSDoc/`@doc` extraction, `D001` validation, `doc --json` and `--from-header` | `doc_emits_a_machine_readable_header_with_jsdoc`, `doc_reports_a_documented_type_mismatch`; package header tests |
| Language server | `morrow lsp`: diagnostics, completion, hover, signature help, definition, document symbols, inlay hints and semantic tokens for one file | 21 crate tests; CLI test `language_server_serves_diagnostics_hover_and_completion`; `docs/editors.md` |
| Plugins | External executables, API version check, explicit permission grants, no execution on install, help discovery | `plugin_install_does_not_execute_*`; 11 plugin unit tests |

The hosted registry, package signatures, compiler import of `.mh` headers, DAP,
C FFI and package build scripts are **not implemented**. The `.mpk` package
itself is real, but a packaged Morrow library cannot yet be imported by the
compiler; it is a distribution artifact plus documentation. The language server
is implemented for one file: `morrow lsp` serves the same parser and checker as
`morrow check`, and the VS Code and Zed extensions in `editors/` use it.

### Bytecode and the VM

- Format: `MORROWBC` magic, major/minor version, flags, FNV-1a checksum, payload
  length, then a fixed-width little-endian encoding of the checked program, its
  expression type table, the source name and length, and embedded assets.
- The major version must match the VM; a newer minor version is rejected.
- Every image is validated before execution: magic, length, checksum, format
  version, duplicate function names, asset names and sizes. A corrupt or
  truncated file is an error, never a panic.
- Limits: 256 MiB payload, 64 MiB per asset, 4096 assets, plus the shared
  runtime limits of 50 million steps and 512 nested calls.
- **What it is not yet:** the image is a *structured* bytecode (one typed
  instruction tree per function), not fixed-width stack or register code. This
  is what lets the VM share the reference evaluator exactly. A fixed-width
  lowering and a full verifier are planned; the container and compatibility
  rules will stay. See `DECISIONS.md` D27.

### Native backend

Implemented for this core:

- `Int`, `Float`, `Bool`, `Text` and `Unit`, functions, literal constants,
  bindings, assignment and compound assignment;
- checked integer arithmetic (overflow and division by zero panic with the same
  exit code as the interpreter), comparison, boolean logic, bit operations;
- `if`/`else if`/`else`, `while`, `loop`, range `for`, `break`, `continue`,
  `return`;
- `print`, `eprintln`, `panic`, `assert`, interpolation;
- `-O0`, `-O1`, `-O2`, `-O3`, `-Os`, `-Oz`; `--release` means `-O2` unless a
  level is given;
- `--cc PATH`, `MORROW_CC_<TARGET>`, `<triple>-gcc`, and `clang --target=...`;
- `--emit-c PATH` keeps the generated C11 source.

Refused with `N001` (a clear diagnostic, never a silent fallback): lists, maps,
records, enums, `Option`, errors and `throws`, views, closures, pattern matching,
JSON, modules, `main` parameters and embedded assets. Use `--fused` for those.
`N002` means the program has no `main`; `N003` is an internal missing type.
There is no implicit numeric conversion in this tier: an annotated binding, a
binary operand and a call argument must all have exactly the expected type.

Targets are declared in `morrow-native/src/target.rs`: `x86_64-linux-gnu`,
`x86_64-linux-musl`, `aarch64-linux-gnu`, `aarch64-linux-musl`,
`x86_64-windows-gnu`, `aarch64-windows-gnu`, `x86_64-macos`, `aarch64-macos` and
`riscv64-linux-gnu`, plus `host`. `morrow target list` shows which compiler this
machine has. Cross builds need a matching C cross compiler and sysroot; this
repository's CI only proves the host target, because no cross toolchain is
installed by default.

The generated C keeps its runtime in the same translation unit. Text is
allocated for the process lifetime; there is no collector in this tier yet. The
counted integer helpers and the float-to-text routine are written to match the
interpreter: whole values with one fixed decimal, other values as shortest
round-trip decimals without exponent notation.

### Fused executables

`morrow build --fused` copies the running `morrow` executable and appends the
bytecode image plus a 40-byte footer. Running the file detects the footer and
executes the payload; `argv` goes to the Morrow program unchanged. `--asset
FILE` and `--assets DIR` embed resources, exposed only through the read-only
`Assets` capability. The VM, format and semantics are the same as the standalone
model.

The host is stripped of debug information before the payload is appended, so a
program built by a debug `morrow` is about 7 MiB rather than the 50 MiB of the
compiler, and about 3.3 MiB from a release compiler. The build message reports
both sizes. `strip` and `upx` rewrite a
file from its sections and delete the payload; the shipped host carries a marker
for this, so such a program reports the missing payload and exits 1 instead of
printing the CLI help (`fused_executable_drops_debug_symbols_and_reports_a_lost_payload`).

Known limits: the output includes the whole CLI binary, so it is measured in
megabytes, not kilobytes; macOS code signing must happen after the payload is
appended; appended data is ignored by ELF, PE and Mach-O loaders but is not a
hardened anti-tamper format. Integrity is a checksum, not a signature.

## Language features

Implemented and tested:

| Area | What works | Test or example |
|---|---|---|
| List literals | `[1, 2, 3]`, nesting, indexing, `len`, `push`, `get`, `map`, `filter`, `sort`, `sortBy`; `map`/`filter` are eager | `eager_collection_calls_do_not_see_later_changes`, `arrays` |
| Concise type syntax | `T[]` is `List<T>`; `T[N]` is a fixed array; suffixes chain, so `Int[]?` and `Int?[]` differ; `{K: V}` is `Map<K, V>` and `type Index = {Text: Int[]}` is a map alias; lowerCamel one-field records keep their product meaning | `concise_array_and_map_types_resolve_to_existing_types`, `types` |
| Object literals | `{ name: "Ada", age: 36 }`, quoted or bare keys, field shorthand, mixed types, dot and fixed-key access, nesting, mutation through a place | `object_literals_support_quoted_keys_and_field_shorthand`, `data` |
| Records | exact-field conversion to a declared `type` at a typed boundary, structural method resolution, no implicit nominal identity | `a_record_converts_to_a_named_type_only_with_exact_fields`, `a_record_with_the_wrong_fields_does_not_convert` |
| Maps | `map { "a": 1 }`, Text and integer keys, index returns `Option`, `insert`, `get`, `keys`, `entries`, `sorted` | `map_missing_keys_are_none_and_accessors_agree`, `maps` |
| `Option` | `T?`, `.Some`, `.None`, `??` right-associative, `match`, `isSome`/`unwrapOr`; `Option<Option<T>>` rejected | `coalesce_is_right_associative`, `nullable` |
| Ranges | `0..n` exclusive, `0..=n` inclusive; `..<` accepted as legacy | `pipelines_insert_the_value_and_ranges_change_spelling`, `ranges` |
| Pipeline | `x \|> f`, `x \|> f(a)`, `x \|> Mod.f(a)`, `x \|> obj.m`, `x \|> obj.m(a)`, `x \|> .m(a)`; left-associative, tighter than `catch`, looser than `??`; eager | `pipelines_accept_bare_calls_calls_and_methods`, `pipe_dot_form_uses_the_value_as_the_receiver`, `pipelines` |
| Enum payloads | positional `Code(Int, Text)`, named `User { name: Text }`, named inside `()`, matching by position or field | `enum_payloads_support_positional_and_named_forms`, `enums` |
| Throwing calls | `fn f() -> T throws E`; a call has type `T`; `E` must be in the caller's set or inside `catch` (`E022`); failure is a signal; `Result` stays explicit | `a_throwing_call_has_its_plain_type_and_propagates_failure`, `errors` |
| Function values | `let f = parse`, `fn() -> Unit throws E` types, calls through values, subset widening of error sets | `a_function_value_keeps_its_error_set`, `throwing_function_values_and_defer_keep_their_contract` |
| `catch` | handles a thrown error and an `Err` result; optional binding; single-error binding is typed, multi-error binding is opaque | `throws_and_catch` |
| `defer` | runs on normal exit, `return`, error propagation and loop exits | `reports_uncaught_error` |
| Iteration | read iteration binds copies; `for mut item in list` writes back; map/range/text and structural changes are rejected | `iteration`, `mutable_iteration_writes_each_element_back` |
| JSON | `Json.parse`, `Json.stringify`, `Json.encode`, `Json.decode<T>`, `Json.Null`, typed accessors, `Option` indexing, lexeme-preserving numbers | `json`, `json-decode` |
| JSON null policy | `None` record fields omitted; `Some(Json.Null)` written as null; missing vs null kept; decoding symmetric | `none_is_omitted_from_a_record_but_some_json_null_is_written` |
| Views | `view T` read receivers and parameters; `mut T` write receivers; writes through a read view rejected (`M020`) | `a_read_view_cannot_be_mutated` |
| Embedded assets | `Assets` capability: `exists`, `readText`, `entries`; read-only, no filesystem access; carried by bytecode and fused images | `fused_executable_embeds_assets`, `vm_reads_only_embedded_assets`, `assets` |

`&T` is still accepted as a legacy spelling of `view T`, and `..<` as `..`.
New code should use the new spellings.

## Not implemented

| Feature | Status |
|---|---|
| `shape` | Removed from v1. Not in the grammar, not parsed. |
| Inline anonymous record types | Not in 0.4 syntax. A record type is written only as `type Name = { ... }`; structural record values are inferred. |
| `is` | Not in the grammar or operator table. Use `match`. |
| `while let` | Not implemented; only `if let` exists. |
| Iterator / lazy adapters / `.collect()` | Not in 0.4. Collection transformations are eager. |
| Traits and conformance | Trait declarations and `extend T : Trait` are parsed; explicit error (`P0102`). `dyn` is `T091`. |
| Generic functions and user generic types | Parsed; explicit error (`T090`). Built-in `List`, `Map`, `Option`, `Result` are generic. |
| Variadic parameters | Parsed; explicit error (`T092`). |
| Multi-dimensional indexing | `m[0, 1]` reports `P0010`; write `m[0][1]`. |
| Array-to-`List` conversion | No implicit conversion; an array stays an array. |
| `extern` / FFI | Parsed as a block and rejected with `P0100`; no foreign calls run. |
| `static` | Reserved and rejected with `P0101`. |
| Full borrow checker | Views are parameter modes plus direct-root alias checks (`M030`). No lifetimes, no view-returning functions. |
| Copy-on-write | The interpreter and VM copy eagerly; the semantic model is value semantics. The native tier allocates text for the process lifetime. |
| Regions / GC / tasks | Lexical `region`/`scope` blocks only; no collector, scheduler, async or structured tasks. |
| Native backend: non-core features | Refused with `N001`; the fused model covers the full language. |
| Direct machine-code backend | Not implemented. Cranelift is the planned next tier; C11 is the current native backend. |
| Fixed-width bytecode lowering | Not implemented; the image is a structured checked tree (D27). |
| Bytecode as an untrusted sandbox | Images are integrity-checked and capability rules still apply, but the VM is not a security sandbox for hostile bytecode. |
| Source modules and package linking | One source file per program; `use std.*` is accepted and ignored. `.mpk` distribution and headers work, but compiled libraries cannot yet be imported by the checker. |
| Hosted registry, accounts, yanking, network fetch | Not implemented; `publish`/`search` use an explicit local registry directory. |
| Package signatures and provenance | Not implemented; the header reserves flags and integrity is SHA-256 only. |
| DAP/REPL, header import, FFI | Not implemented; `doc --from-header` can render a header outside a compiler. The LSP is implemented for one file (`morrow lsp`); there is no debug adapter or REPL. |
| `morrow fmt`, `lint`, `repl` | Not implemented; the CLI says so. `update` is implemented for local registries. |
| Cross-compilation CI | Targets and compiler discovery exist; only the host target is built in this repository's tests. |

## Conformance

- `examples/models.morrow` is the shared core program: checked arithmetic,
  functions, loops, text, interpolation, floats and booleans. It runs through the
  interpreter, the bytecode VM, a fused executable and a native executable with
  identical output (`all_four_execution_models_print_the_same_output`).
- Every runnable manifest program is built as bytecode and compared with its
  expected output under `morrow vm`.
- Native `hello`, `fizzbuzz`, `functions` and `models` are compared with the
  interpreter, as are floats, checked overflow/division, loop shadowing and NUL
  bytes in text. A feature outside the native core is expected to fail with
  `N001`; `native_backend_refuses_unsupported_features_instead_of_miscompiling`
  asserts that no executable is written.
- Integer literals do not adapt to `Float`; `2.0 + 1`, `let n: Float = 1` and
  `1.0 == 1` are `T030` errors in the shared checker
  (`numeric_literals_do_not_adapt_to_float`).
- A fused executable with a damaged payload reports corruption and exits 1
  (`corrupt_fused_executable_reports_an_error`).
- Program arguments are checked in all runnable models
  (`fused_and_vm_programs_take_the_same_arguments_as_the_interpreter`).
- The type table's start-offset collision is regression-tested implicitly by
  interpolation; the parser now shifts inline expression spans.
- The workspace runs 178 tests: unit tests for each crate, package/plugin tests,
and end-to-end CLI tests that build and execute real artifacts. One of those
tests starts `morrow lsp` and exchanges initialize, diagnostics, completion,
document symbols and shutdown messages over stdio.

## How to check the claims

```bash
cargo fmt --all -- --check
cargo build
cargo test --workspace
python3 tools/check_spec.py
python3 tools/check_examples.py --historical

./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow run examples/args.morrow alpha beta
./target/debug/morrow test examples/tests.morrow

./target/debug/morrow build --bytecode examples/hello.morrow -o hello.mbc
./target/debug/morrow vm hello.mbc

./target/debug/morrow build --fused examples/assets.morrow \
    --asset examples/words.txt -o assets-app
./assets-app

./target/debug/morrow build examples/fizzbuzz.morrow -O2 -o fizzbuzz
./fizzbuzz

./target/debug/morrow target list

# inside a project with morrow.toml:
./target/debug/morrow package .
./target/debug/morrow inspect <name>-<version>.mpk --list --verify
./target/debug/morrow doc --json examples/functions.morrow
```

`tools/check_examples.py` reads `examples/manifest.tsv`, compares exact stdout
with `examples/expected/*.out`, and with `--historical` type-checks the v0.1
programs without running them.

## Repository layout

- `crates/morrow-syntax` — lexer, AST, parser.
- `crates/morrow-semantics` — types and checker.
- `crates/morrow-interpreter` — runtime, JSON codec, assets, test runner.
- `crates/morrow-bytecode` — image format, validation, fused container.
- `crates/morrow-vm` — image loading and execution.
- `crates/morrow-native` — targets, C emitter, toolchain driver.
- `crates/morrow-diagnostics` — codes, spans, rendering.
- `crates/morrow-lsp` — the `morrow lsp` language server.
- `crates/morrow-cli` — the `morrow` command.
- `editors/vscode` — the VS Code extension (TextMate grammar, LSP client, run
  commands).
- `editors/zed` — the Zed extension, with a tree-sitter grammar in
  `editors/zed/grammars/morrow`.
- `docs/editors.md` — setup and limits for both extensions.

`examples/` has 29 current programs, all listed in
`examples/manifest.tsv`. 28 run with their expected output;
`examples/assets.morrow` is type-checked there and built with an embedded asset
in the CLI tests. `examples/v0.1/` keeps the 10
previous programs as history; it is not part of the current example set.

## Explicitly unsupported (by design)

Implementation inheritance, token macros, implicit numeric conversion,
truthiness, assignment as an expression, `static mut`, a stable language ABI,
and a second syntax for `&T` beyond the legacy spelling are absent from Morrow
by design.
