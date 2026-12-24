# 12 — Modules, packages and dependency management

Status: **normative**.

## 12.1 From one file to a monorepo

| Scale | Mechanism |
|---|---|
| one file | a module in the `script` profile, no manifest needed |
| one package | `morrow.toml` + `src/` |
| several packages | workspace with shared lockfile and build cache |
| many teams | registry, semver policy, vendoring, reproducible builds |

The single-file case is a hard requirement: `morrow run hello.morrow` MUST work
without a manifest, a directory, or a build step beyond compilation.

## 12.2 Modules, OOP modes and logical packages

Morrow keeps one module system. File paths, logical `package` declarations,
dependencies and explicit imports all resolve through the same checker and
module API; they are not competing mechanisms.

### 12.2.1 Project OOP mode

`morrow.toml` selects one organization mode:

```toml
[language]
oop_mode = "hybrid"   # "project", "file" or "hybrid"; default is "hybrid"
```

| Mode | Project-wide discovery | Logical packages | Explicit imports | File globs |
|---|---|---|---|---|
| `project` | yes | yes | yes | yes |
| `file` | no | no (`package` is `T014`) | yes; required for other files | yes (direct child files only) |
| `hybrid` (default) | yes | yes | yes | yes |

An unknown value is a manifest error that lists the three valid values. A
project without `[language]` uses `hybrid`. Removing `[language]` or setting
`oop_mode = "hybrid"` is the safe migration from explicit version-1 imports:
existing imports keep working while project-wide discovery is added.

- **Project OOP** discovers public and `pub(package)` OOP declarations
  (`type`, `enum`, `extend` methods, functions and constants) project-wide.
  Developers can add `package` declarations for logical organization and still
  use explicit imports for clarity or for colliding names. This is close to
  Kotlin, Java and Haxe organization, with Morrow's `type` + `extend` model in
  place of `class` (Morrow has no `class` keyword or inheritance).
- **File OOP** follows an explicit dependency model. Declarations in another
  file are visible only after an explicit file import. The checker never adds
  project-wide declarations. `import entities.player` makes the file's public
  declarations available; braces and file globs shorten import lists without
  changing the dependency boundary. A `package` declaration is rejected with
  `T014`.
- **Hybrid OOP** is the default. Project-wide discovery, logical packages,
  explicit file imports, package imports, namespace aliases and globs all work
  together. Explicit imports take precedence over discovery for the same name;
  discovery never overrides a local declaration.

All three modes keep the meaning of records (`type`), enums, `extend` methods,
constructors, generics and visibility. Import style never changes type layout,
method dispatch or copy semantics.

### 12.2.2 Logical packages

```morrow
package game.entities

pub type Player = { pub health: Int }
pub type Enemy = { pub damage: Int }
```

- `package a.b.c` is a logical name, not a physical directory requirement.
  Files in different directories can share a package, and one directory can
  hold several packages.
- A file has at most one `package` declaration. It must appear before items
  (P0017), except that `@file:` attributes may precede it.
- Packages are available in `project` and `hybrid` modes. They are a syntax
  error in `file` mode (`T014`).
- Files without an explicit package participate through their file module path
  (for example `entities.player`).
- Package identity is the dotted name. Package order is sorted by name so
  diagnostics and resolution are deterministic.
- Package membership spans files. A package API merges its files' exported
  declarations and marks conflicting duplicate names ambiguous; an unqualified
  use reports `T013` instead of picking one file.
- Package names and declarations do not depend on capitalization. Capitalized
  names are the convention for types and lowercase names for values or packages,
  but resolution uses declaration identity, not spelling conventions.

### 12.2.3 Import syntax

`use` and `import` are synonyms. A brace group and `*` globs are accepted by
the same parser and resolver.

| Form | Meaning |
|---|---|
| `import entities.player` | imports the file module; its visible declarations are unqualified and the path's first segment names the module |
| `import entities.player as p` | imports the file module as namespace alias `p` only; bare declarations are not exposed |
| `import game.entities` | imports the logical package contents unqualified (the first segment names the package) |
| `import game.entities as entities` | imports the package as namespace alias `entities`; use `entities.Player` |
| `import game.entities.Player` | imports one selected declaration (`Player`) unqualified |
| `import game.entities.*` | package glob: every visible declaration of that package |
| `import entities.*` in a file-oriented project | file glob: every direct `.morrow` child file of `entities` (not subdirectories, not the importing file) |
| `import entities.{player, enemy}` | multiple file modules in one statement |
| `import game.entities.{Player, Enemy}` | multiple selected declarations in one statement |
| `import game.{entities, systems}.*` | group glob: applies `*` to each group item |
| `import game.{entities as ent, systems as sys}` | per-item namespace aliases |

Rules:

- Exact dependency, file and package paths resolve longest-prefix first.
  Package paths take precedence over file paths in `project` and `hybrid`.
- A trailing `*` on a dependency or package imports its contents; on a
  directory path it imports direct `.morrow` child files. File glob candidates
  are considered relative to the importing file's directory and then relative
  to the source root, are sorted, and exclude the importing file. Only direct
  children match, so unrelated nested files are not pulled in.
- A single alias on a whole group (`import game.{...}.* as x`) is rejected
  (`P0020`); alias each item instead. Selected declarations cannot be aliased
  individually (import the package as a namespace to rename it).
- `std` imports are accepted and ignored for compatibility. `crate` imports are
  an error (`M010`); use file module paths or logical packages.
- Missing paths, missing members and globs that match nothing report `T006`.
- `import game.entities.Player` is the selected-declaration form. Bare
  `import game.entities` imports the package contents unqualified; use
  `as name` for a namespace. This matches existing Morrow `use` behavior and
  avoids a hidden namespace that changes meaning when a wildcard is added.

### 12.2.4 Visibility and access control

- Private declarations are visible only in their defining file.
- `pub` declarations are exported from their file, package and dependency API.
- `pub(package)` declarations are exported in the package API for files in the
  same logical package (or for two files with no explicit package), and are
  hidden from other packages. An explicit import or qualified use from another
  package reports `T012`.
- External dependencies export `pub` declarations only.
- Visibility also applies to package aliases, direct package paths, globs and
  selected imports; an alias never bypasses visibility.
- In `file` mode, files have no logical package context. `pub` is the boundary
  between files; `pub(package)` in a project file exports to files that share
  the same package identity when packages exist, otherwise it follows the
  same-file package rule.

### 12.2.5 Name resolution and ambiguity

Resolution order is fixed and local declarations always win:

1. local declarations in the current file;
2. explicit imports (selected declarations, unqualified modules and packages);
3. project-wide discovery in `project` and `hybrid` modes;
4. imported packages/files reachable by an explicit namespace alias or
   fully-qualified package path.

Rules:

- An explicit import suppresses project-wide discovery for that name.
- Duplicate names inside one package API and names exposed by two different
  discovered packages are recorded as ambiguous. An unqualified use reports
  `T013` and lists the origins. A qualified name (`pkg.a.value()` or
  `a.value()`) resolves the specific declaration.
- Two explicit imports that expose the same name conflict and report `T013`.
- Namespace aliases must be unique; conflicting aliases report `T013`.
- Module-qualified types keep working for fields, methods, patterns and
  constructors without exposing the bare type name; for example an alias
  import requires `entities.Player { ... }`, not `Player { ... }`.
- Resolution is deterministic: sorted module order, sorted candidates and
  no dependence on file discovery order or capitalization.
- `T006` reports unknown/missing modules or declarations; `T010` reports an
  unknown type in a literal/pattern/annotation; `T011` reports an unknown
  value or function.

### 12.2.6 Circular dependencies

- **M-1.** Explicit imports that form a cycle between distinct logical packages
  (including default file packages) are an error (`M-1`) and the diagnostic
  prints the cycle, for example `pkg.a -> pkg.b -> pkg.a`.
- Cyclic imports within one logical package remain legal: its files are merged
  into one package API, and cross-file references resolve without forward
  declarations.
- In `file` mode there are no logical packages; mutual file imports are allowed
  and resolved by the shared module loader. They still add build-order
  coupling and should be avoided in new code.
- Project-wide discovery creates no implicit import edges, so packages can
  reference each other through discovery without an import cycle. Adding an
  explicit import edge that closes a package cycle triggers `M-1`.
- Project source modules are built in three deterministic API-resolution passes,
  which settles cross-file and cross-package type references while keeping
  output independent of file order.

### 12.2.7 Dependency tracking, incremental behavior and tooling

- The loader discovers all project `.morrow` files under `src/` (or under the
  project root when `src/` is absent), skips hidden directories and common
  build/output directories (`target`, `dist`, `examples`, `tests`,
  `node_modules`), and recomputes file and package APIs only from current
  sources.
- Each `morrow check`, `run`, `test` or `lsp` document analysis reads changed
  project files again; there is no persistent build cache. Editing an imported
  file is reflected on the next command. The language server compares manifest
  and source stamps and reloads project modules, completions, diagnostics,
  go-to-definition and package APIs when a source file changes.
- `morrow check`, `run` and `test` load direct dependencies plus all project
  sources. `morrow lsp` uses the same `morrow-semantics` project loader and
  checker; it does not implement a second resolver. Completion, hover,
  signature help and go-to-definition consume the checker's resolved imports,
  visibility, package modules and project discovery.
- Native, bytecode and fused `morrow build` include multi-file project sources
  and packages. Bytecode and fused builds run the full module semantics; direct
  native builds resolve multi-file project types, constants and unqualified
  functions inside the native core and report `N001` outside it. Native builds
  link C libraries, fused builds for C-library programs use the native
  standalone executable, and bytecode builds reject C-library imports.
  `morrow package` packages a single library source file today.
- Transitive package dependencies are not loaded, and go-to-definition jumps to
  project source files and project packages, not into external dependency
  archives or C headers.

### 12.2.8 Migration between modes

| From → to | What changes |
|---|---|
| single file → `project` | add `package` declarations as needed; imports become optional |
| `file` → `hybrid` | existing file imports keep working; imports can be removed gradually and packages added |
| `project` → `file` | add explicit file imports for every cross-file name and remove `package` declarations (otherwise `T014`) |
| any → `hybrid` | add `[language] oop_mode = "hybrid"` or remove `[language]`; review names that become ambiguous (`T013`) |

To avoid surprises when enabling discovery, keep explicit imports for names
that might collide, and use package namespace aliases or direct qualified package
paths when two packages share a declaration name.

## 12.3 Packages

```toml
[package]
name = "morrow-http"
version = "0.4.2"
edition = "2026"
description = "HTTP client and server primitives"
license = "Apache-2.0"
repository = "https://github.com/morrow-lang/http"
min-profile = "system"          # needs threads; see 07 F-9
authors = ["..."]
keywords = ["http", "network"]

[dependencies]
morrow-url = "1.2"
morrow-tls = { version = "2.0", optional = true }

[capabilities]
provides = ["http-client", "http-server"]
requires = ["net:connect", "net:listen"]

[profiles]
app = { features = ["std"] }
embedded = { exclude = true }   # this package cannot build there

[syntax]
style = "braces"

[build]
generators = ["tools/gen_status_codes.morrow"]

[[bench]]
name = "throughput"
harness = "criterion"
```

Rules:

- **M-2.** Versions are semver. `1.2` means `^1.2`, `=1.2.3` pins, `~1.2` allows
  patch. Git dependencies are allowed for development and must record an exact
  commit in the lockfile; a registry version is always an immutable `.mpk`
  artifact, never a moving git branch. `morrow pkg install` pins git
  dependencies to a commit; compiler import requires an installed or cached
  dependency ([26 §26.4](26-ecosystem.md#264-dependencies)).
- **M-3.** There are **no feature flags**. Optional functionality is a separate
  package or a trait the caller passes in. Reason: feature unification across a
  diamond dependency silently enables code the author did not test, which is the
  single largest source of "it builds on my machine" in Rust's ecosystem.
  Conditional compilation exists only for target and profile (`cfg`), which are
  uniform across the graph.
- **M-4.** Conditional dependencies are by target only:
  `[target.'linux'.dependencies] epoll = "1"`. A dependency cannot be conditional
  on another package's features, because features do not exist.
- **M-5.** A dependency edge declares whether native code is involved
  (`native = ["raylib"]`). The build surfaces a native-dependency list, so a
  supply-chain review sees every C library in the graph in one place.
- **M-6.** A dependency that is never referenced is pruned from the build.
  There is no `optional` flag, because that would be a feature flag with another
  name; code that must not be linked either is not imported or lives in a
  separate package.

### Resolution

- Version selection is **maximal satisfying** within the declared ranges, with a
  preference for the smallest number of distinct versions of the same package.
- The resolver never upgrades across a major version. Two major versions may
  coexist, and the types are distinct: `morrow-url 1.2` and `morrow-url 2.0` are
  different packages to the type checker, so a value cannot silently cross.
- Resolution is deterministic: same inputs, same lockfile, byte for byte.
- **M-7.** The lockfile `morrow.lock` records each package's content hash, source
  (registry, workspace, vendored), version, and the resolved dependency edges.
  It is committed. CI builds with `--locked` and fails on any difference.

### Distribution packages

A package is distributed as a `.mpk` archive. The archive carries a manifest,
`bytecode/main.mbc` or `bytecode/lib.mbc`, resources, generated headers, docs,
native libraries and dependency archives or extracted directories. The container
and its integrity rules are in [26](26-ecosystem.md). Runtime dependencies are
copied under `dependencies/`; development dependencies stay in the manifest.
`morrow install` writes `morrow.lock` with a SHA-256 for each resolved package
from a path, git or registry source. A hosted registry with accounts and
packages is implemented. `morrow check`, `morrow run`, `morrow test` and
`morrow lsp` import direct dependencies from path directories, installed
`.mpk` packages or the registry (downloading and caching missing archives),
including project `.morrow` sources, logical packages and flexible imports.
Bytecode/native `morrow build` and transitive dependency loading are still
limited; see [docs/modules.md](../docs/modules.md) and
[docs/libraries.md](../docs/libraries.md).

### Workspaces

```toml
[workspace]
members = ["crates/*", "tools/*"]
resolver = "2"
```

One lockfile, one target directory, one build cache. A member can depend on
another by path; publishing rewrites the path dependency to a registry version
with the same version number (checked at publish time).

## 12.4 Dependencies and capabilities

A library's authority is not declared in the manifest — it is in its function
signatures ([07 §7.2](07-effects.md#72-capabilities)). The manifest adds policy on
top:

- `requires` lists the capabilities the package's **own entry points** need
  (for a binary) or that its documented usage assumes (for a library). It is
  documentation for `morrow audit` and a check for `morrow publish`.
- The **caller** decides what to grant. A dependency that asks for `Net` but only
  receives an `Fs` cannot open a socket, regardless of what its manifest says.
- `[capabilities] deny = [...]` in the root package is enforced at compile time
  for code in the graph: constructing a denied capability is an error, even in a
  dependency. This is defence in depth, not the safety mechanism.

**M-8.** Sandboxed dependencies: `morrow build --sandbox-deps` compiles
dependencies' generators in a filesystem sandbox with read-only access to
`src/`. It is the default for registry packages and can be disabled for local
path dependencies during development.

## 12.5 The registry

- Immutable versions: a published version cannot be replaced or deleted. A
  broken version can be **yanked** (hidden from resolution, still fetchable for
  existing lockfiles) with a reason.
- **M-9.** Publishing requires: a lockfile, a reproducible build, green tests on
  the supported target matrix, and a capability manifest. A package that cannot
  reproduce its own build is rejected.
- Signatures: every published artifact is signed; the registry maintains a
  transparency log (append-only Merkle tree) so a compromised account cannot
  silently rewrite history. This is roadmap for 1.0; v0.4 reserves the package
  header flag for signatures, verifies SHA-256 integrity, and does not claim the
  signing infrastructure exists.
- Dependency confusion is prevented structurally: a package's registry is part of
  its identity, and a private registry cannot satisfy a public package's
  dependency unless the root explicitly opts in with `allow-private`.
- `morrow audit` reports: capabilities per package, `unsafe` blocks per package,
  native libraries, unmaintained dependencies (last release > 2 years), and
  yanked versions in the lockfile.

## 12.6 Reproducible builds

Reproducibility is a requirement, not a nice-to-have, because it is the only way
a signature on a package means anything.

- No timestamps, no hostnames, no absolute paths in artifacts (`--remap-path-prefix`
  is always on for registry builds).
- Sorted iteration everywhere in the compiler and the build system.
- Generators are sandboxed and deterministic ([08 K-6](08-comptime.md#83-comptime-fn)).
- Native dependencies are built from vendored source or from a recorded system
  package version; a binary fetched from the network is never part of a build.
- `morrow build --reproducible` produces a bit-identical artifact, verified by
  building twice in different directories and comparing hashes. The registry does
  this at publish time and records the hash.

## 12.7 Vendoring and offline work

```bash
morrow vendor            # copy all sources into vendor/
morrow build --offline   # never touch the network
morrow build --frozen    # require the lockfile to be complete and unchanged
```

A vendored tree is byte-identical to the registry content and checked against the
lockfile hash at build time. Offline builds are a first-class supported mode,
because air-gapped and regulated environments are real, and because CI should not
depend on a registry's availability.

## 12.8 Publishing checklist

```text
morrow fmt --check
morrow lint --deny warnings
morrow test --all-targets --deterministic
morrow check --abi                 (if native dependencies)
morrow build --reproducible --locked
morrow doc --check-links
morrow publish --dry-run           (prints capabilities, unsafe count, deps)
morrow publish
```

Every step is also a CI template generated by `morrow new --ci github`.

## 12.9 Semver for the things that actually break users

A language with effects and inferred types needs a more precise compatibility
contract than "public API". Chapter [20 §20.3](20-evolution.md#203-semver-for-a-language-with-effects) defines it
in full; the summary for package authors:

| Change | Kind |
|---|---|
| Add a private item | patch |
| Add a public item | minor |
| Add a defaulted parameter, add a variant to a `@sealed` enum, add a field with a default | minor |
| Remove or rename a public item; add a required parameter; narrow a return type; add an effect to a public function (`alloc` → `{alloc, block}`); remove a capability parameter; add a `throws` to a function | major |
| Widen a parameter type, remove an effect, add a capability parameter with a default | minor |
| Change behaviour without a signature change | major if observable |

The `morrow semver-check` tool diffs two interface files and reports the
classification, so "did I break anyone?" is a command, not an argument.
