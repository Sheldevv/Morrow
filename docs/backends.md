# Backend support matrix and conformance

Morrow executes one checked program in four primary execution models plus the
specialized fused-VM/MPK and WebAssembly hosts. This page is the practical
support matrix for the four models covered by `tools/conformance.py`:

| Model | Command | What runs |
|---|---|---|
| Interpreter | `morrow run FILE [-- ARGS...]` | Direct evaluation of the checked syntax tree; semantic reference |
| Bytecode VM | `morrow build --bytecode FILE -o IMAGE.mbc` then `morrowvm IMAGE.mbc [ARGS...]` | Portable structured bytecode image (`MBC1`) on the standalone VM |
| Fused VM | `morrow build --fused FILE -o APP` then `./APP [ARGS...]` | Standalone executable with the VM and embedded image; no runtime installation |
| Native | `morrow build FILE -o APP` then `./APP [ARGS...]` | Genuine target-native machine code through C11 code generation and the host C compiler |

Interpreter, bytecode VM and fused VM share the checked-AST evaluator, so they
agree by construction. The native compiler emits independent C11 code with its
own runtime helpers; it is checked against the interpreter by tests and by the
conformance harness. All four share the same lexer, parser, checker and
diagnostics.

## Feature matrix

Legend: **Yes** = implemented and executed by tests; **Partial** = listed
subset works, the rest reports `N001`; **N001** = refused with a clear `N001`
diagnostic and no executable written.

| Feature group | Interpreter | Bytecode VM | Fused VM | Native |
|---|---|---|---|---|
| Primitives, `Int`/`Float`/`Bool`/`Text`/`Number`, checked arithmetic, casts, logic, bit operations | Yes | Yes | Yes | Yes |
| Literal constants, globals, bindings, assignment, compound assignment, `if`/`else` values | Yes | Yes | Yes | Yes |
| Functions, recursion, pipelines, interpolation, format specifiers (`x X b o d`, float `.N`, width) | Yes | Yes | Yes | Yes |
| Records (`type`/`class` data layout, object literals and structural record mapping), tuples, destructuring `let`, field/index access, equality, defaults | Yes | Yes | Yes | Yes |
| `extend` methods, `view` parameters, implicit `self`, `mut self` methods | Yes | Yes | Yes | Yes |
| Closures, read-only captures, callback inference, higher-order list helpers | Yes | Yes | Yes | Yes |
| Generic `List<T>` (Int, Text, struct, nested, Option elements), literals, indexing, `for`/`for mut`, all documented list helpers, `List.new`/`List.of` | Yes | Yes | Yes | Yes |
| `Option<T>`: `.Some`/`.None`, `??`, `map`/`filter`/`andThen`/`orElse`/`unwrap*`/`contains`, equality, `match`, formatting | Yes | Yes | Yes | Yes |
| Text methods: `len`, `isEmpty`, `trim`, `contains`, `startsWith`, `endsWith`, `split`, `splitWhitespace`, `lines`, `bytes`, `replace`, `indexOf`, `lastIndexOf`, `slice`, `clone`, ASCII `toLower`/`toUpper` | Yes | Yes | Yes | Partial (case mapping ASCII-only) |
| Unit enums, enum formatting/equality | Yes | Yes | Yes | Yes |
| Payload enums, exhaustive `match` on payload variants | Yes | Yes | Yes | Yes |
| `Result`, `throws`/`?`/`catch`, typed error propagation | Yes | Yes | Yes | Yes |
| Default parameters, variadic parameters and spread | Yes | Yes | Yes | Yes |
| Generic functions, generic methods, explicit type arguments | Yes | Yes | Yes | Yes |
| User generic classes/aliases, multiple/nested parameters, trait bounds | Yes | Yes | Yes | Yes |
| User traits, default methods, static dispatch, built-in protocols (`Comparable`, `ToText`, `Clone`, `Equatable`, primitive `toText`/`compare`) | Yes | Yes | Yes | Yes |
| Classes with constructors/`init`, `@struct`/`@cstruct`/`extern c type` conversions, `Number` class products | Yes | Yes | Yes | Yes |
| `Map`, `Set`, `Queue`, `Stack`, `Deque`, `TextBuilder`, conversions (`toSet`/`toQueue`/`toStack`/`toDeque`) | Yes | Yes | Yes | Yes |
| Lazy `Iterator<T>` and terminal operations | Yes | Yes | Yes | Yes |
| `std.text` qualified helpers, UTF-8/hex/Base64/URL/UTF-16 codecs, `Char`/`Bytes`, Unicode indexing helpers | Yes | Yes | Yes | Yes |
| Regex (`Regex`, `std.text.regex*`) | Yes | Yes | Yes | Yes |
| `Json`, `std.data` CSV/TOML/XML, typed data parsing | Yes | Yes | Yes | Yes |
| `Fs`, `File` streams, `std.fs` path helpers, `std.io` input/formatted output | Yes | Yes | Yes | Yes |
| Capabilities `Args`, `Env`, `System`, `Process`, `Clock`, `Assets` (`main` parameters) | Yes | Yes | Yes | Yes |
| `std.time`, `std.sys`, `std.cli` (`ArgParser`), `std.collections` namespace functions | Yes | Yes | Yes | Yes |
| `std.math`/`std.core` functions, `Option`/`List`/`Text` core methods listed above | Yes | Yes | Yes | Yes |
| Multi-file project modules (`morrow.toml`, `project`/`file`/`hybrid` discovery), project functions/constants | Yes | Yes | Yes | Yes |
| Leniency profiles other than strict, purity/contracts/attributes beyond the supported struct attribute | Yes | Yes | Yes | Partial (profiles, purity and `@struct` pass official examples; contracts remain untested natively) |
| FFI / C libraries / plugins / concurrency | Yes (capability/FFI rules as documented) | Limited (C-library imports rejected) | Yes (shared libraries via `--fused-vm`) | Partial (packaged C libraries link natively; arbitrary `extern` blocks are not lowered) |
| Embedded assets (`--asset`/`--assets`, `Assets` capability) | Yes with fused host | Yes in image | Yes | Yes (official assets check and capability cases pass) |

The specialized `--fused-vm` MPK model and the WebAssembly playground are
covered by their own tests (`fused_targets.rs`, `fused_runtime.rs`,
`hosting/test/wasm.test.mjs`); they share the same bytecode VM.

## Native backend coverage

Implemented native features, matching the table above:

- Core types and operators, checked integer arithmetic with interpreter panic
  exit code 101, float text formatting including `:.N` precision interpolation;
- functions, globals, constants, recursion, blocks, `if` as value, `while`,
  `loop`, range/list `for`, `for mut`, `break`, `continue`, `return` and
  `defer`;
- records/struct literals, structural record mapping, tuples, destructuring
  `let`, field and fixed-key access, struct/tuple/list/Option equality,
  formatting of all native values;
- user trait declarations, `extend Target : Trait` static dispatch, default trait methods materialized for the target type, primitive `toText`/`compare`/`equals`/`lessThan`/`clone` methods; `extend` methods, `view` parameters, `mut self` via pointer; closures with
  read-only captured locals; generic `List` with all list helpers listed in
  [collections.md](collections.md), `Option` methods and `match`;
- Text methods listed above, interpolated format specifiers, `print`,
  `eprintln`, `panic`, `assert`;
- `morrow build` with `-O0`..`-Oz`, `--release`, `--cc`, `--emit-c`,
  `MORROW_CC_<TARGET>`, and the target list.

The native backend now lowers throwing functions, `Result`, payload and
recursive enums, pattern matching, default/variadic parameters and spread,
generic functions/methods/classes/aliases/bounds, classes and constructors,
traits and protocol dispatch, the extended collections and iterators,
`Json`/regex/data/text/filesystem/I/O/time/system/CLI namespaces, `std.net`,
`std.concurrent`, `std.db`, `std.media`, `std.gui`, `Char`/`Bytes`,
capabilities and non-strict leniency examples. There are no remaining declared
native `N001` cases in the official example or feature-conformance inventory.
A construct outside the tested native core that code generation cannot lower
still reports `N001` and writes no executable instead of miscompiling.

Known semantic/policy limits of the current native tier:

- `Text.toLower`/`Text.toUpper` map ASCII bytes only; the interpreter and VM
  perform Unicode-aware case mapping. Programs that depend on non-ASCII case
  conversion are not yet at parity.
- Text and list storage is allocated for the process lifetime (no collector),
  and list pushes use heap growth; the native tier is intended for programs of
  the size of the official examples and tests.
- The generated runtime is C11 and depends on the selected C toolchain/ABI.
  Only the host target is exercised by local CI; cross targets are reported by
  `morrow target list` and require a matching cross compiler.
- Contracts and arbitrary `extern` FFI blocks outside the packaged-library
  path are not lowered by the native tier.

## Conformance harness

`tools/conformance.py` runs every official runnable example and every feature
case under `tests/conformance/` on all four models, compares stdout byte for
byte, checks exit status, separates compilation failures from runtime failures,
and reports native `N001` diagnostics separately. It copies each feature case
(including resource files and `morrow.toml` multi-file projects) into a fresh
temporary directory so filesystem tests are isolated.

```bash
# Run everything and print the report
python3 tools/conformance.py

# Run one backend or a subset
python3 tools/conformance.py --backend native --filter collections

# Regenerate the committed inventory after changing coverage
python3 tools/conformance.py --examples --features --write-inventory
```

Outputs:

- [conformance/inventory.json](conformance/inventory.json) — machine-readable
  feature/example/backend results, test counts and grouped `N001` limits;
- [conformance/examples.md](conformance/examples.md) — example conformance
  inventory table;
- [conformance/features.md](conformance/features.md) — feature conformance
  inventory and remaining native `N001` table.

Current results (24 December 2026):

- 75 manifest entries: 73 runnable examples, 1 test-runner example
  (`tests.morrow`), 1 compile-only check (`assets.morrow`). The two non-run
  entries are documented skips for executable backends.
- Interpreter, bytecode VM, fused VM and native: 73/73 runnable examples pass
  with exact output; 0 output mismatches and 0 unexpected failures.
- Feature conformance tests: 28 cases; interpreter, bytecode VM, fused VM and
  native all pass 28/28. There are no remaining expected or unexpected `N001`
  cases.

## Semantic mismatches found and fixed in this increment

- `continue` inside a `for mut` loop skipped the index increment and hung at
  runtime; the native loop now advances the index before `continue`.
- `return` inside a loop or block used the block's expected value type instead
  of the function's return type and silently dropped the return value.
- List equality emitted raw C `==` on list structs; it now uses the generated
  per-element list equality helper.
- Float interpolation precision (`{value:.N}`) was ignored natively; it now
  formats with fixed precision to match the interpreter.
- Method receivers that were array literals picked up the enclosing method
  call's type from the shared type table, mis-typing `List.chunked`; array
  literal typing now checks element consistency.
- `Text.clone`, `List.new`/`List.of`, tuple values/destructuring and structural
  records were added to the native tier to remove avoidable `N001` gaps.
- Strict C compilation (`-Wall -Wextra -Werror`) exposed const/indentation/
  pointer warnings in the generated sort helpers; the generated code now
  compiles cleanly under the existing FFI strict-compile test.
- `Map.remove` now returns `Option<V>` with the removed value instead of a
  `Bool`; it returns `.None` when the key is absent.
- Struct-list element field assignment uses lvalues, recursive payload enums
  are pre-registered and boxed, generic helpers are prototyped before
  definitions, and tuple/structural-record conversions accept equal field
  layouts.
