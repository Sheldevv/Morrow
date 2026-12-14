# Changelog

## Unreleased

### Added

- Concise array and map type syntax. `T[]` means `List<T>`, `T[N]` means the
  fixed array `[T; N]`, and suffixes chain so `Int[]?` and `Int?[]` stay
  distinct. `{K: V}` means `Map<K, V>`, including in aliases such as
  `type Index = {Text: Int[]}`. Generic spellings and one-field lowerCamel
  record declarations keep their existing meaning.
- `examples/types.morrow` and its expected output.

## 0.2.0 — 13 December 2026

Consistency, correctness and implementation pass. The language behaviour, the
normative grammar, the examples and the documentation now describe one model.

### Changed (breaking)

- A call to `fn f(...) -> T throws E` has type `T`. Failure is a typed signal
  checked against the caller's error set; `?` passes a throwing call's value
  through. `Result<T, E>` is now an explicit value type only. Function types
  `fn(...) -> T throws E` carry their error set, with subset widening for
  function values. See `DECISIONS.md` D2 and D25.
- Object literals support field shorthand `{ name, age }`; quoted keys still
  always need `: value`. Inline record types in signatures are rejected.
- `for mut item in list` is implemented for `List` and fixed arrays and writes
  each element back. Read-only iteration still binds copies.
- JSON duplicate object keys are rejected instead of resolved by last-wins.
- The workspace version is now 0.2.0.

### Added

- `examples/iteration.morrow`, `examples/data.morrow` and promoted versions of
  the enum, error, pattern and temperature programs.
- `examples/manifest.tsv` and `tools/check_examples.py`: every current example
  runs and is compared with `examples/expected/*.out`; `--historical`
  type-checks the v0.1 programs.
- Regression tests for the throwing model, throwing function values, `defer` on
  failure, object shorthand, mutable iteration, eager collection calls, JSON
  duplicate keys and Map lookup.

### Fixed

- The checker and interpreter agree that a throwing call returns its plain
  value; `?` no longer type-errors on such a call.
- `.Ok` and `.Err` construction keeps the `Result` type at run time.
- A local function value can be called; the checker no longer says "unknown
  function".
- Function values keep their error set in the type, and a narrower set fits a
  wider function type.
- `?` on a failed `Result` raises its `Err` payload, not the `Result` wrapper;
  `?` on an expression that can neither fail nor produce a `Result` is rejected.
- Unsupported `trait`, conformance, `extern`, `static` and top-level `region`
  declarations are errors, not warnings, so they cannot exit successfully.
- Duplicate literal keys in `map { ... }` are rejected, and a positional
  argument cannot follow a named one.
- The formal grammar has no duplicate `visibility`, no undefined `place`, and
  matches the parser for shorthand, `for mut`, labelled loops, `if`/`else if`,
  map keys, single-index places, pipelines, `catch`, patterns, extern
  declarations and operator precedence.
- Documentation no longer claims inline record types, `is`, `while let`, lazy
  iterators or `.collect()` are part of v0.2.

### Removed

- `examples/proposed/`: supported sketches moved into `examples/`; the rest are
  design text in `SYNTAX-REDESIGN.md`.

## Unreleased — redesign implemented (revision 3)

### Added

- List, object and map literals; record conversion with exact field sets;
  dot and fixed-key access; Map index returns `Option`.
- First-class `Json`: `parse`, `stringify`, `encode`, `decode<T>`, `Json.Null`,
  typed accessors, `Option<Json>` indexing, lexeme-preserving numbers.
- `view T` read views and `T?` nullable types.
- `0..n` and `0..=n` ranges.
- The `|>` pipeline with bare references, calls, method references and the
  leading-dot receiver form.
- `catch` handles both a thrown error and an `Err` result; the binding is
  optional.
- New examples for objects, maps, nested data, JSON, typed decoding, nullable
  values, generics, closures, pipelines, ranges and files. The v0.1 programs
  are kept in `examples/v0.1/`.
- `MIGRATION.md`.

### Changed (breaking)

- An object literal is always a record; `map { ... }` is the only map literal.
- `&T` is legacy; `view T` is the documented spelling.
- `..<` is legacy; `..` is the exclusive range.
- Map and JSON indexing return `Option`.
- `Option.None` record fields are omitted by the JSON encoder; see
  `DECISIONS.md` D18.
- `shape` is removed from v1.
- Iteration binds immutable copies; mutation needs a place.

### Fixed

- Pipeline precedence: `catch` is now looser than `|>`, and `??` is
  right-associative.
- `?` no longer panics on a value from a `throws` call.
- Nested generic types such as `List<List<Int>>` parse.
- A record value keeps working after conversion to a declared type when
  indexed with a fixed key.

## Unreleased — design proposal

No compiler change. Documents only.

### Revision 2 — correction pass

- Object literals are always records, so quoted and unquoted keys no longer
  change the type. Maps use the explicit `map { ... }` literal.
- `type` stays nominal. Anonymous object shapes are structural and convert to a
  declared type only when the field sets match exactly.
- JSON object lookup returns `Option`, so a missing key and an explicit null
  stay different. Typed accessors and a strict `require` were added.
- JSON numbers keep their exact lexeme instead of becoming `Float`.
- `Option` encodes as null by default; omission is opt-in per field.
- The grammar delta is complete, with no undefined production. Pipeline and
  eager-collection semantics are defined.
- `examples/` is back to the runnable v0.1 programs. The proposed programs live
  in `examples/proposed/` and are labelled as proposals.
- The test count in `IMPLEMENTATION_STATUS.md` now matches a real run: 58
  passed, 0 failed.

### Added

- `SYNTAX-REDESIGN.md`: three syntax directions, an evaluation, a recommended
  direction, a JSON-inspired data model, updated EBNF, implementation impact
  and a migration plan.
- `examples/data.morrow` and `examples/json.morrow`: nested records, arrays and
  a `Json` round trip in the proposed syntax.

### Changed

- `examples/` is rewritten in the proposed syntax. The v0.1 programs are kept in
  `examples/v0.1/`.

## 0.1.0 — 2026-12-13

First working reference toolchain.

### Added

- Rust workspace with `morrow-diagnostics`, `morrow-syntax`, `morrow-semantics`,
  `morrow-interpreter` and `morrow-cli`.
- Lexer with spans, all keywords, numeric suffixes, text interpolation, raw and
  byte strings, nested comments and newlines.
- Recursive-descent parser for functions, types, enums, `extend`, `const`,
  `use`, attributes and the full expression/statement core.
- Type checker with nominal types, structs, enums, `distinct`, aliases,
  `Option`/`Result`, error sets, copy semantics, write-view rules with
  direct-root alias rejection, capability types, purity checks and match
  exhaustiveness.
- Tree-walking interpreter with value semantics, checked integer arithmetic,
  recursion, closures, methods, per-parameter `mut` write-back, `defer`,
  `catch`/`?`, patterns, lists, maps, text methods, contracts and
  capability-backed `Fs`/`Args`/`Clock`.
- `morrow new`, `init`, `run`, `check`, `test`, `doc`, `audit`, `clean`.
- 58 tests, including CLI end-to-end tests, nine executable examples and a test
  file.

### Known limits

- No native backend. The interpreter is the only execution engine.
- No copy-on-write, regions, GC, tasks, traits, generics, modules or FFI.
- `fmt`, `lint`, `repl`, `add`, `remove` and `update` are not implemented and
  say so.

See `IMPLEMENTATION_STATUS.md` for the full matrix.
