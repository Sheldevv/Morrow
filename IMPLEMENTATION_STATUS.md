# Morrow implementation status

Version 0.2.0 — 13 December 2026.

This file is the honest account of what the repository does. The specification
in `spec/` describes the language; this implementation is the reference
toolchain. A feature is listed as **implemented** only when its syntax, type
checking and runtime behaviour work and a test executes it. Parsing alone is
not support.

## Redesigned syntax and data system

The redesign in [SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md) is implemented in the
reference interpreter. Revision 3 resolves the consistency review: pipeline
forms, record conversion, Option/JSON null, one JSON API, iteration copies,
`shape` removal, precedence and enum payloads.

Implemented and tested:

| Area | What works | Test |
|---|---|---|
| List literals | `[1, 2, 3]`, nesting, indexing, `len`, `push`, `get`, `map`, `filter`, `sort`, `sortBy` | `object_literals_are_records_with_mixed_field_types`, `arrays` example |
| Object literals | `{ name: "Ada", age: 36 }`, quoted or bare keys, mixed field types, dot and fixed-key access, nesting, mutation through a place | `object_literals_are_records_with_mixed_field_types` |
| Records | exact-field conversion to a declared `type` at a typed boundary, structural method resolution, no implicit nominal identity | `a_record_converts_to_a_named_type_only_with_exact_fields`, `a_record_with_the_wrong_fields_does_not_convert` |
| Maps | `map { "a": 1 }`, Text and integer keys, index returns `Option`, `insert`, `get`, `sorted` | `map_literals_index_and_iterate_in_key_order` |
| `Option` | `T?`, `.Some`, `.None`, `??` right-associative, `match`, `isSome`/`unwrapOr` | `coalesce_is_right_associative`, `nullable` example |
| Ranges | `0..n` exclusive, `0..=n` inclusive; `..<` accepted as legacy | `pipelines_insert_the_value_and_ranges_change_spelling` |
| Pipeline | `x \|> f`, `x \|> f(a)`, `x \|> Mod.f(a)`, `x \|> obj.m`, `x \|> obj.m(a)`, `x \|> .m(a)`; left-associative, tighter than `catch`, looser than `??`; eager | `pipelines_accept_bare_calls_calls_and_methods`, `pipe_dot_form_uses_the_value_as_the_receiver`, `pipelines_stay_eager_and_catch_wraps_the_whole_pipe` |
| Enum payloads | positional `Code(Int, Text)`, named `User { name: Text }`, named inside `()`, matching by position or field | `enum_payloads_support_positional_and_named_forms` |
| `catch` | handles a thrown error and an `Err` result; optional binding | `throws_and_catch`, `pipelines_stay_eager_and_catch_wraps_the_whole_pipe` |
| Iteration | binds an immutable copy; writes need a place and then persist | `iterating_a_list_binds_copies` |
| JSON | `Json.parse`, `Json.stringify`, `Json.encode`, `Json.decode<T>`, `Json.Null`, `has`, typed accessors, index returns `Option<Json>` | `json_distinguishes_missing_from_null_and_round_trips_numbers`, `json_decodes_into_a_typed_record_and_encodes_it_back` |
| JSON null policy | `None` record fields omitted; `Some(Json.Null)` written as null; missing key vs explicit null kept; decoding symmetric | `none_is_omitted_from_a_record_but_some_json_null_is_written` |
| JSON numbers | stored as source lexemes, never rounded | same test (large integer round trip) |
| Views | `view T` read receivers and parameters; `mut T` write receivers; writes through a read view rejected (`M020`) | `a_read_view_cannot_be_mutated` |

`&T` is still accepted as a legacy spelling of `view T`, and `..<` as `..`.
New code should use the new spellings.

## Not implemented

| Feature | Status |
|---|---|
| `shape` | Removed from v1. Not in the grammar, not parsed. Inline anonymous record types are available. |
| Traits and conformance | Parsed; explicit error (`P0102`, `T091`). |
| Generic functions and user generic types | Parsed; explicit error (`T090`). Built-in `List`, `Map`, `Option`, `Result` are generic. |
| Full borrow checker | Views are parameter modes plus direct-root alias checks (`M030`). No lifetimes, no view-returning functions. |
| Copy-on-write | Containers copy eagerly; the semantic model is value semantics. |
| Regions | `region`/`scope` are lexical blocks. |
| Native backend | None. `morrow run` interprets. Cranelift is planned. |
| Modules and packages | One file per program; `use std.*` is accepted and ignored. |
| `morrow fmt`, `lint`, `repl`, `add`, `remove`, `update` | Not implemented; the CLI says so. |

## How to check the claims

```bash
cargo fmt --all -- --check
cargo build
cargo test
python3 tools/check_spec.py
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow test examples/tests.morrow
```

## Repository layout

- `crates/morrow-syntax` — lexer, AST, parser.
- `crates/morrow-semantics` — types and checker.
- `crates/morrow-interpreter` — runtime, JSON codec, test runner.
- `crates/morrow-diagnostics` — codes, spans, rendering.
- `crates/morrow-cli` — `morrow` command.

`examples/` uses the redesigned syntax and runs. `examples/v0.1/` keeps the
previous programs as history. `examples/proposed/` holds later design sketches;
each file says it is a proposal.

## Explicitly unsupported (by design)

Implementation inheritance, token macros, implicit numeric conversion,
truthiness, assignment as an expression, `static mut`, and a stable language ABI
are absent from Morrow by design.
