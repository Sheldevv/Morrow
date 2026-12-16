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

## 12.2 Modules

- File path is module path ([01 §1.9](01-syntax.md#19-modules-on-disk)).
- Items are private by default; `pub`, `pub(package)` export.
- `use` imports; `pub use` re-exports. Glob imports are not allowed
  (`use foo.*` is an error): they make name resolution and refactoring
  non-local, and the compiler cannot report an unused import precisely.
- Cyclic imports **within a package** are legal. The compiler schedules the SCC;
  no forward declarations are needed.
- **M-1.** Cycles **between packages** are an error at resolution time, with the
  cycle printed. Engineering reason: cross-package cycles make build order
  non-monotone, break incremental caching, and are almost always a sign that a
  third package is missing.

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
  artifact, never a moving git branch. The current client records `git` sources
  but does not fetch them ([26 §26.4](26-ecosystem.md#264-dependencies)).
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
packages is implemented, but compiler import of packages as described in §12.5
is not implemented yet.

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
