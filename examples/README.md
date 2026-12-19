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
| [math.morrow](math.morrow) | `std.math` math, random numbers and noise |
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
| [language-expansion.morrow](language-expansion.morrow) | `Number`, `alias`, class styles, `@struct`/`@cstruct` and capitalization-free concise types |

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

## Chapter 17 examples
These 26 programs match the sections of [the code examples chapter](../spec/17-examples.md). Every one runs with the current toolchain; the section text says what is still future design.
| Example | Shows |
|---|---|
| [spec17-01-hello.morrow](spec17-01-hello.morrow) | Hello, world and `print` |
| [spec17-02-variables.morrow](spec17-02-variables.morrow) | `let`, `var`, `const`, conversions and destructuring |
| [spec17-03-functions.morrow](spec17-03-functions.morrow) | expression bodies, default values and read views |
| [spec17-04-closures.morrow](spec17-04-closures.morrow) | closures, `sortedBy`, `filter` and `map` |
| [spec17-05-collections.morrow](spec17-05-collections.morrow) | maps, lists, sorted iteration and key checks |
| [spec17-06-patterns.morrow](spec17-06-patterns.morrow) | recursive enums, `match` and guards |
| [spec17-07-generics.morrow](spec17-07-generics.morrow) | a concrete stack, typed helpers and nested collections |
| [spec17-08-objects.morrow](spec17-08-objects.morrow) | methods on an enum as data-oriented objects |
| [spec17-09-data-oriented.morrow](spec17-09-data-oriented.morrow) | parallel list columns for particle state |
| [spec17-10-errors.morrow](spec17-10-errors.morrow) | typed errors, `throw`, `throws` and `catch` |
| [spec17-11-files.morrow](spec17-11-files.morrow) | reading, writing and checking files with `Fs` |
| [spec17-12-json.morrow](spec17-12-json.morrow) | typed JSON decode and encode, dynamic parse |
| [spec17-13-http.morrow](spec17-13-http.morrow) | response validation and typed error mapping |
| [spec17-14-async.morrow](spec17-14-async.morrow) | ordered page collection model |
| [spec17-15-parallel.morrow](spec17-15-parallel.morrow) | brightening images with `for mut` |
| [spec17-16-gui.morrow](spec17-16-gui.morrow) | a counter state, message and view model |
| [spec17-17-game.morrow](spec17-17-game.morrow) | a headless game world step |
| [spec17-18-foreign.morrow](spec17-18-foreign.morrow) | a safe native-style wrapper in pure Morrow |
| [spec17-19-memory.morrow](spec17-19-memory.morrow) | alignment, a bump cursor and capacity checks |
| [spec17-20-compile-time.morrow](spec17-20-compile-time.morrow) | building a prime table and squares |
| [spec17-21-plugin.morrow](spec17-21-plugin.morrow) | plugin metadata and a filtered text operation |
| [spec17-22-systems.morrow](spec17-22-systems.morrow) | a UART register model and byte iteration |
| [spec17-23-application.morrow](spec17-23-application.morrow) | a task store with files, JSON, errors and tests |
| [spec17-24-leniency.morrow](spec17-24-leniency.morrow) | leniency profiles, scopes and documented cast conversions |
| [spec17-25-dynamic.morrow](spec17-25-dynamic.morrow) | dynamic `Json` conversions and the checked `Json.decode` boundary |
| [spec17-26-isolation.morrow](spec17-26-isolation.morrow) | `isolate`, retries, fallbacks and independent error isolation |

## Projects

| Project | Shows |
|---|---|
| [oop/](oop/README.md) | project, file and hybrid OOP modes; packages, aliases, selections, globs, a library consumer, a large project and a mixed codebase |
| [ecosystem/](ecosystem/README.md) | an application that packages and documents |
| [morrow-library/](morrow-library/README.md) | a library package with a header and docs |
| [c-library/](c-library/README.md) | a C library packaged as a native library |

The historical programs in [v0.1/](v0.1) use the old syntax. They still
type-check, and `tools/check_examples.py --historical` checks them.
