# Changelog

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
