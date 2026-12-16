# Example programs

Every top-level `.morrow` file runs with the current toolchain. The exact
output is checked by [tools/check_examples.py](../tools/check_examples.py)
against [manifest.tsv](manifest.tsv).

Run one program from the repository root:

```bash
cargo build
./target/debug/morrow run examples/hello.morrow
```

## Start here

| Example | Shows |
|---|---|
| [hello.morrow](hello.morrow) | the smallest program |
| [variables.morrow](variables.morrow) | `let`, `var`, interpolation |
| [functions.morrow](functions.morrow) | functions, defaults, extension methods |
| [args.morrow](args.morrow) | program arguments |
| [io.morrow](io.morrow) | `std.io` standard input and output |
| [tests.morrow](tests.morrow) | `@test` functions and `assert` |

## Data and types

| Example | Shows |
|---|---|
| [types.morrow](types.morrow) | `T[]`, `T[N]`, `{K: V}`, records |
| [structs.morrow](structs.morrow) | record types, `extend`, `view` and `mut` |
| [enums.morrow](enums.morrow) | enums and patterns |
| [nullable.morrow](nullable.morrow) | `T?`, `.Some`, `.None`, `??` |
| [arrays.morrow](arrays.morrow) | lists and fixed arrays |
| [maps.morrow](maps.morrow) | map literals, lookup, sorted iteration |
| [nested.morrow](nested.morrow) | nested data |
| [models.morrow](models.morrow) | one program on all four execution models |

## Control flow and functions

| Example | Shows |
|---|---|
| [fizzbuzz.morrow](fizzbuzz.morrow) | loops and conditionals |
| [iteration.morrow](iteration.morrow) | `for`, `for mut`, ranges |
| [ranges.morrow](ranges.morrow) | `0..n` and `0..=n` |
| [patterns.morrow](patterns.morrow) | pattern matching |
| [pipelines.morrow](pipelines.morrow) | the `\|>` pipeline |
| [closures.morrow](closures.morrow) | closures |
| [generics.morrow](generics.morrow) | generic types and methods |
| [objects.morrow](objects.morrow) | methods and dynamic dispatch |

## Errors, files and data formats

| Example | Shows |
|---|---|
| [errors.morrow](errors.morrow) | `Result`, `?`, `throws IOError` |
| [leniency.morrow](leniency.morrow) | `@file:leniency`, strict overrides, widening and `isolate` |
| [files.morrow](files.morrow) | the `Fs` capability |
| [json.morrow](json.morrow) | the `Json` type |
| [json-decode.morrow](json-decode.morrow) | decoding JSON into data |
| [wordcount.morrow](wordcount.morrow) | text, maps and files together |
| [temperature.morrow](temperature.morrow) | floats and typed functions |
| [data.morrow](data.morrow) | data processing |
| [assets.morrow](assets.morrow) | embedded assets in a fused build |

## Projects

| Project | Shows |
|---|---|
| [ecosystem/](ecosystem/README.md) | an application that packages and documents |
| [morrow-library/](morrow-library/README.md) | a library package with a header and docs |
| [c-library/](c-library/README.md) | a C library packaged as a native library |

The historical programs in [v0.1/](v0.1) use the old syntax. They still
type-check, and `tools/check_examples.py --historical` checks them.
