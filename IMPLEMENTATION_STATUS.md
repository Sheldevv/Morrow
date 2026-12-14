# Morrow implementation status

Version 0.2.0 — 13 December 2026.

This file is the honest account of what the repository does. The specification
in `spec/` describes the language; this implementation is the reference
toolchain. A feature is listed as **implemented** only when its syntax, type
checking and runtime behaviour work and a test or a current example executes it.
Parsing alone is not support.

## Redesigned syntax and data system

The redesign in [SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md) is implemented in the
reference interpreter. Revision 3 resolves the consistency review: pipeline
forms, record conversion, Option/JSON null, one JSON API, iteration, `shape`
removal, precedence, enum payloads and the throwing model.

Implemented and tested:

| Area | What works | Test or example |
|---|---|---|
| List literals | `[1, 2, 3]`, nesting, indexing, `len`, `push`, `get`, `map`, `filter`, `sort`, `sortBy`; `map`/`filter` are eager | `eager_collection_calls_do_not_see_later_changes`, `arrays` |
| Concise type syntax | `T[]` is `List<T>`; `T[N]` is a fixed array; suffixes chain, so `Int[]?` and `Int?[]` differ; `{K: V}` is `Map<K, V>` and `type Index = {Text: Int[]}` is a map alias; lowerCamel one-field records keep their product meaning | `concise_array_and_map_types_resolve_to_existing_types`, `types` |
| Object literals | `{ name: "Ada", age: 36 }`, quoted or bare keys, field shorthand `{ name, age }`, mixed field types, dot and fixed-key access, nesting, mutation through a place | `object_literals_support_quoted_keys_and_field_shorthand`, `data` |
| Records | exact-field conversion to a declared `type` at a typed boundary, structural method resolution, no implicit nominal identity | `a_record_converts_to_a_named_type_only_with_exact_fields`, `a_record_with_the_wrong_fields_does_not_convert` |
| Maps | `map { "a": 1 }`, Text and integer keys, index returns `Option`, `insert`, `get`, `keys`, `entries`, `sorted` | `map_missing_keys_are_none_and_accessors_agree`, `maps` |
| `Option` | `T?`, `.Some`, `.None`, `??` right-associative, `match`, `isSome`/`unwrapOr`; `Option<Option<T>>` rejected | `coalesce_is_right_associative`, `nullable` |
| Ranges | `0..n` exclusive, `0..=n` inclusive; `..<` accepted as legacy | `pipelines_insert_the_value_and_ranges_change_spelling`, `ranges` |
| Pipeline | `x \|> f`, `x \|> f(a)`, `x \|> Mod.f(a)`, `x \|> obj.m`, `x \|> obj.m(a)`, `x \|> .m(a)`; left-associative, tighter than `catch`, looser than `??`; eager | `pipelines_accept_bare_calls_calls_and_methods`, `pipe_dot_form_uses_the_value_as_the_receiver`, `pipelines` |
| Enum payloads | positional `Code(Int, Text)`, named `User { name: Text }`, named inside `()`, matching by position or field | `enum_payloads_support_positional_and_named_forms`, `enums` |
| Throwing calls | `fn f() -> T throws E`; a call has type `T`; `E` must be in the caller's set or inside `catch` (`E022`); failure is a signal; `Result` stays explicit | `a_throwing_call_has_its_plain_type_and_propagates_failure`, `a_throwing_call_needs_its_error_in_the_caller`, `errors` |
| Function values | `let f = parse`, `fn() -> Unit throws E` types, calls through values, subset widening of error sets; parameters and results invariant | `a_function_value_keeps_its_error_set`, `a_narrower_throwing_function_fits_a_wider_function_type`, `throwing_function_values_and_defer_keep_their_contract` |
| `catch` | handles a thrown error and an `Err` result; optional binding; single-error binding is typed, multi-error binding is an opaque error set | `throws_and_catch`, `a_throwing_call_is_caught_by_catch_without_an_error_set` |
| `defer` | runs on normal exit, `return`, error propagation and loop exits | `throwing_function_values_and_defer_keep_their_contract`, `reports_uncaught_error` |
| Iteration (read) | `for item in items` binds an immutable copy; a structural change during the loop is safe | `iterating_a_list_binds_copies`, `immutable_iteration_stays_a_snapshot_and_mutable_changes_are_refused` |
| Iteration (write) | `for mut item in list` over a mutable place; write-back after every pass; nested mutation; `continue`/`break` persist; map/range/text rejected (`T034`); structural change rejected (`M030`) | `mutable_iteration_writes_each_element_back`, `mutable_iteration_rejects_a_map_and_an_immutable_place`, `mutable_iteration_rejects_a_structural_change`, `iteration` |
| JSON | `Json.parse`, `Json.stringify`, `Json.encode`, `Json.decode<T>`, `Json.Null`, `has`, typed accessors, index returns `Option<Json>`; duplicate keys rejected | `json_distinguishes_missing_from_null_and_round_trips_numbers`, `json_rejects_duplicate_object_keys`, `json` |
| JSON null policy | `None` record fields omitted; `Some(Json.Null)` written as null; missing key vs explicit null kept; decoding symmetric; standalone `None` is null but is not round-trip injective | `none_is_omitted_from_a_record_but_some_json_null_is_written` |
| JSON numbers | stored as source lexemes, never rounded; owned text, so no reference into the input survives | same test (large integer round trip) |
| Views | `view T` read receivers and parameters; `mut T` write receivers; writes through a read view rejected (`M020`) | `a_read_view_cannot_be_mutated` |

`&T` is still accepted as a legacy spelling of `view T`, and `..<` as `..`.
New code should use the new spellings.

## Not implemented

| Feature | Status |
|---|---|
| `shape` | Removed from v1. Not in the grammar, not parsed. |
| Inline anonymous record types | Not in v0.2 syntax. A record type is written only as `type Name = { ... }`; structural record values are inferred. |
| `is` | Not in the grammar or operator table. Use `match`. |
| `while let` | Not implemented; only `if let` exists. |
| Iterator / lazy adapters / `.collect()` | Not in v0.2. Collection transformations are eager. |
| Traits and conformance | Trait declarations and `extend T : Trait` are parsed; explicit error (`P0102`). `dyn` is `T091`. |
| Generic functions and user generic types | Parsed; explicit error (`T090`). Built-in `List`, `Map`, `Option`, `Result` are generic. |
| Variadic parameters | Parsed; explicit error (`T092`). |
| Multi-dimensional indexing | `m[0, 1]` reports `P0010`; write `m[0][1]`. |
| Array-to-`List` conversion | No implicit conversion; an array stays an array, and a list literal is a list unless an array type is expected. |
| `extern` / FFI | Parsed as a block and rejected with the error `P0100`; no foreign calls run. |
| `static` | Reserved and rejected with the error `P0101`; no mutable or immutable static storage. |
| Full borrow checker | Views are parameter modes plus direct-root alias checks (`M030`). No lifetimes, no view-returning functions. |
| Copy-on-write | The interpreter copies eagerly; the semantic model is value semantics. |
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
python3 tools/check_examples.py --historical
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow test examples/tests.morrow
```

`tools/check_examples.py` reads `examples/manifest.tsv`. It validates every
current example, compares exact stdout with `examples/expected/*.out`, and with
`--historical` type-checks the v0.1 programs without running them.

## Repository layout

- `crates/morrow-syntax` — lexer, AST, parser.
- `crates/morrow-semantics` — types and checker.
- `crates/morrow-interpreter` — runtime, JSON codec, test runner.
- `crates/morrow-diagnostics` — codes, spans, rendering.
- `crates/morrow-cli` — `morrow` command.

`examples/` has 27 current v0.2 programs, listed in `examples/manifest.tsv`.
`examples/v0.1/` keeps the 10 previous programs as history; it is not part of
the current example set. There is no `examples/proposed/` directory: the
supported sketches were promoted, and the rest are design text in
`SYNTAX-REDESIGN.md`.

## Explicitly unsupported (by design)

Implementation inheritance, token macros, implicit numeric conversion,
truthiness, assignment as an expression, `static mut`, and a stable language ABI
are absent from Morrow by design.
