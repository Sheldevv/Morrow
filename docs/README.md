# Morrow documentation

These guides explain how to use the reference toolchain in this repository.
They describe what the toolchain does today.

| Guide | What it covers |
|---|---|
| [Getting started](getting-started.md) | build the compiler, run your first program, use the five execution models |
| [Backend support matrix](backends.md) | interpreter, bytecode VM, fused VM and native feature matrix, native `N001` limits, conformance harness and test counts |
| [Installation](installation.md) | prebuilt releases, support levels, checksums, building from source, file locations |
| [Command reference](cli.md) | every implemented command, options, environment variables and exit codes |
| [Command-line applications](cli-apps.md) | `ArgParser`, flags, options, subcommands, help, tables, progress bars and terminal helpers |
| [Input and output](io.md) | `std.io`, Python-style `input`, `readLine`, `readAll`, output helpers and the stream capabilities |
| [Core helpers](core.md) | predeclared `Option`, `Result` and `Range` helpers and the `std.core` utilities |
| [Iterators](iterators.md) | lazy `Iterator<T>` adapters and terminal operations |
| [Collections](collections.md) | eager `List`, `Map` and `Set` methods, callbacks, searches, safe removal, insertion, set algebra, iteration and collection semantics |
| [Math, random numbers and noise](math.md) | `std.math` constants, floating-point and integer helpers, seeded random generators and deterministic noise |
| [Data formats](data.md) | `Json`, CSV, TOML and XML parsing and formatting in `std.data` |
| [Files and paths](fs.md) | the `Fs` capability, `File` streams, directories, metadata and `std.fs` path helpers |
| [Time](time.md) | ISO timestamps, calendar fields, durations and clocks in `std.time` |
| [Environment and system](sys.md) | `Env`, `Process`, `System`, `Args` and `std.sys` platform helpers |
| [Text](text.md) | `std.text` trim, case, split, join, contains, replace, chars, lines, UTF-8/UTF-16/hex/Base64/URL encodings and search helpers |
| [Regex](regex.md) | the `Regex` type, supported syntax and `std.text.regex*` helpers |
| [Configurable leniency](leniency.md) | leniency profiles, attribute targets, project `[syntax]` configuration, conversions, `isolate` error boundaries and safety guarantees |
| [Numbers, aliases, classes and struct attributes](types-and-classes.md) | the `Number` type, transparent aliases, class declaration styles, `@struct` / `@cstruct` / `extern c type` and concise type disambiguation |
| [Project organization, packages and imports](modules.md) | OOP modes (`project`, `file`, `hybrid`), logical `package` declarations, file/package/glob imports, aliases, visibility, ambiguity, cycles and migration |
| [Packages and dependencies](packages.md) | `.mpk` format, four package kinds, manifests, semver, lockfiles, git and registry dependencies, signatures, offline installs |
| [Package registry](registry.md) | self-hosted and hosted registries, CLI configuration, the `/api/v1` HTTP API, security model and limits |
| [Toolchains](toolchains.md) | `toolchain.toml`, component kinds and contracts, permissions, selection, packaging and publishing |
| [Plugins](plugins.md) | `plugin.toml`, discovery, installation, permissions and limits |
| [Libraries](libraries.md) | Morrow libraries, C libraries, headers, docs and dependencies |
| [Website](website.md) | the unified site: docs, packages, accounts, downloads, the WebAssembly playground with Monaco syntax highlighting, hosting on FreeBuff Sites and local tests |
| [CI/CD and releases](ci-cd.md) | GitHub Actions workflows, build matrix, artifact names, checksums, release metadata and release steps |
| [Editor support](editors.md) | the language server, the VS Code extension and the Zed extension |
| [Troubleshooting](troubleshooting.md) | common errors and what they mean |
| [Contributing](contributing.md) | repository map, checks, language, website and release workflow |
| [Example programs](../examples/README.md) | a guided index of every example |
| [Example conformance inventory](conformance/examples.md) | generated four-backend results for every manifest example |
| [Feature conformance inventory](conformance/features.md) | generated four-backend results for the feature conformance suite and native `N001` table |

## Design documents

The guides are practical. The design is in:

- [README.md](../README.md) — the language and the thesis.
- [spec/](../spec/00-vision.md) — the numbered specification.
- [ARCHITECTURE.md](../ARCHITECTURE.md) — how the compiler and ecosystem are built.
- [DECISIONS.md](../DECISIONS.md) — the decisions and their reasons.
- [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) — what works and
  what does not.
- [MIGRATION.md](../MIGRATION.md) — changes between releases.
- [CHANGELOG.md](../CHANGELOG.md) — release notes.
- [Language roadmap](roadmap/language-evolution.md) — the full language vision,
  feature rules and phases.
- [Standard-library roadmap](roadmap/standard-library.md) — the full module
  vision, boundaries and dependencies.
- [Roadmap progress tracker](roadmap/progress.md) — current status, evidence,
  completed increments and next tasks.

When a guide and `IMPLEMENTATION_STATUS.md` disagree, the status file is
correct.
