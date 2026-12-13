# Changelog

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
