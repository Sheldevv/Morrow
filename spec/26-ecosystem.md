# 26 — Ecosystem: packages, headers, plugins and registries

Status: **normative** for the `.mpk` container, package manifests, dependency
representations, generated headers, the external-command plugin contract,
semantic versioning, package signatures, toolchains and the registry API;
**design** for hosted public services and editor integration. See §26.12 for
the v0.5 implementation status; some older rules below are marked by the
update in that section.

This chapter resolves a conflict in older text: [15 §15.12](15-tooling.md#1512-what-the-toolchain-refuses-to-be)
said there was no plugin system. That rule is replaced by the bounded
external-command plugin contract in §26.6. Plugins cannot change the compiler,
the formatter or the language; they add commands and targets through a separate
process.

## 26.1 Two portable formats

| Format | Magic | Purpose |
|---|---|---|
| `.mbc` | `MORROWBC` | one checked program or library image for the VM |
| `.mpk` | `MORROWPK` | a distributable package: metadata, code, resources, headers, native libraries and dependencies |

`.mpk` is **not** a renamed ZIP. It is a versioned container with an explicit
manifest, an entry index, per-entry SHA-256 hashes, per-entry compression and a
package hash. Random-access reads use the index; a reader never has to unpack the
whole archive.

## 26.2 The `.mpk` container

All integers are little-endian. The fixed header is 160 bytes.

```text
offset  size  field
0       8     magic "MORROWPK"
8       2     major version (1)
10      2     minor version (0)
12      4     flags (reserved; zero means no signature)
16      8     manifest offset
24      8     manifest length
32      8     index offset
40      8     index length
48      32    SHA-256 of the manifest bytes
80      32    SHA-256 of the index bytes
112     32    SHA-256 of the whole package with this field zeroed
144     16    reserved, zero
```

The manifest is UTF-8 TOML. The index follows the payload area:

```text
u32 entry count
per entry:
  u32 path length, UTF-8 path bytes
  u8  compression method (0 stored, 1 DEFLATE)
  u8  flags
  u16 reserved
  u64 payload offset
  u64 stored length
  u64 original length
  32  SHA-256 of the original bytes
8   "MPKEND!!"
```

Rules:

- **P-1.** A reader MUST reject a wrong magic, an unsupported major version, a
  newer minor version, a truncated header/manifest/index, a hash mismatch, a
  duplicate path, an absolute path, a path with `..`, an empty path segment, a
  method other than 0 or 1, and an entry outside the data area.
- **P-2.** Limits: 4096 entries, 256 MiB per entry, 1 GiB per package. A reader
  MUST NOT panic on malformed input.
- **P-3.** The package hash covers the whole file with bytes 112–144 zeroed.
  It detects corruption. It is not a signature and does not prove origin.
- **P-4.** An entry path uses `/`, is relative and is case-sensitive. The
  reserved metadata paths are:

```text
manifest
metadata/package.toml
bytecode/main.mbc          executable
bytecode/lib.mbc           library
headers/<name>.mh          machine-readable API header (JSON)
docs/...                   documentation
resources/...              application resources
native/<platform>/...      native libraries
dependencies/...           dependency packages
plugin.toml                toolchain entry point
```

- **P-5.** The package version is the format version, not the library version.
  A feature that changes an existing field requires a major format bump. An
  optional new entry or flag requires a minor bump.
- **P-6.** Writers sort entries by path, use fixed-width encoding and write no
  timestamps or host paths. Two builds of the same inputs MUST be byte-identical.
- **P-7.** DEFLATE is used only when it is smaller than the stored bytes. Entries
  whose extension is already compressed (`png`, `jpg`, `zip`, `gz`, `mpk`, `mbc`
  and similar) stay stored. `--store` disables compression for inspection.
- **P-8.** Identical entry content (same SHA-256, length and method) is stored
  once; multiple index entries point to the same payload range.
- **P-9.** Opening a package reads the header, manifest and index only. Entry
  bytes are read on demand.
- **P-10.** A nested dependency is validated before it is stored. A package
  cannot contain both `dependencies/name.mpk` and `dependencies/name/...`.

## 26.3 Project types

The `[package] kind` field is one of:

| Kind | Artifact |
|---|---|
| `application` | runnable program: CLI, desktop app, game, server |
| `library` | Morrow implementation as `.mbc` plus generated `.mh` header and docs |
| `native-library` | C libraries under `native/<platform>/` plus C/Morrow headers |
| `toolchain` | development dependency: plugin entry, generator or build tool |

A library is checked with `check_library`: every body and signature is checked,
but a `main` function is not required. The package holds `bytecode/lib.mbc` and
`headers/<name>.mh`; it does not include source by default.

**Limitation.** The reference compiler cannot yet import a compiled Morrow
library by reading its header. Library packages are reproducible distribution
artifacts, and `morrow doc --from-header` can render them, but source-level
linking and name resolution across packages remain future work. This is stated
in `IMPLEMENTATION_STATUS.md`; it is not claimed as complete.

Native-library packages use this layout:

```text
raylib.mpk
├── manifest
├── bytecode/lib.mbc          optional Morrow helpers + C binding stubs
├── native/
│   ├── linux-x86_64/libraylib.so
│   ├── linux-x86_64/libraylib.a
│   └── windows-x86_64/raylib.dll
├── headers/
│   ├── raylib.mh
│   └── raylib.h
├── docs/
└── metadata/
```

A native-library project with `src/lib.morrow` compiles its pure Morrow helpers
together with generated C-header declaration stubs into `bytecode/lib.mbc`.
`metadata/package.toml` records `bytecode = "bytecode/lib.mbc"` when the
package contains that module. Native-only packages with no Morrow source omit
both and continue to expose synthetic declaration stubs. A consumer MUST use
the real packaged bytecode when present, MUST report an invalid bytecode entry
with the package and entry name, MUST report a missing entry for library
packages or when metadata declares bytecode, and MUST NOT silently replace a
missing or invalid helper module with synthetic external-function stubs.

Not every platform needs both static and dynamic libraries. A consumer must
select a compatible platform directory. C interoperability is still **not
implemented** ([11](11-ffi.md)); packaging a C library does not create a working
FFI binding.

## 26.4 Dependencies

A dependency is a version string or a table:

```toml
[dependencies.graphics]
path = "../graphics"
representation = "nested"        # or "extracted"

[dependencies.audio]
version = "1.2"
registry = "../registry"

[dev-dependencies.morrow-wasm]
path = "../morrow-wasm"
```

Two representations are defined for the same logical package:

```text
dependencies/graphics.mpk                 nested archive
dependencies/graphics/manifest            extracted directory
dependencies/graphics/bytecode/...
dependencies/graphics/resources/...
```

- **D-1.** Both representations expose the same logical package: the same
  manifest, entries and hashes. `PackageReader` reads entries lazily; its
  convenience `dependency` view materialises that dependency's entries so both
  representations return the same map.
- **D-2.** A package MAY mix representations per dependency (hybrid packaging).
- **D-3.** Runtime dependencies are packaged under `dependencies/`.
  Development dependencies stay in the manifest and are not copied into a
  runtime package by default.
- **D-4.** Local path dependencies are supported for development and packaging.
  A path may be a `.mpk` file or a project directory; directories are built
  recursively, with a depth limit of 16 and cycle detection.
- **D-5.** `morrow install` resolves local path and local-registry dependencies,
  copies each `.mpk` into `.morrow/packages/`, and writes `morrow.lock` with the
  package name, version, source and SHA-256. A later install honours the locked
  registry version and verifies its hash; path dependencies stay live. `morrow
  update` is the explicit way to move to a newer registry version. It does not
  use the network.
- **D-6.** A `git` dependency is represented in the manifest but the current
  client does not fetch it. Use a checked-out path or a local registry. The
  manifest records the source so a future client can resolve it.
- **D-7.** Version selection is maximal satisfying within a local registry.
  `morrow add` writes `^<resolved>` unless `--version` gives an explicit
  requirement; `morrow update` deliberately ignores the old requirement, picks
  the newest available version and rewrites it as `^<new>`. This is an upgrade,
  not a silent compatible refresh.
  A bare `1.2` matches the 1.2 line, a bare `1.2.3` is an exact pin, and
  `~1.2.3` allows patch updates. A hosted resolver with a shared lockfile and
  multi-version graphs is future work.
- **D-8.** The resolver is deterministic for the same local registry and
  manifest. Entries are sorted and hashes are content-based.

### Package identity and official namespace shorthand

A package name is either an unqualified legacy name `name` or a qualified
identity `@publisher/name`. Each segment contains only ASCII letters, digits,
`-`, `_` and `.`; a qualified identity has exactly one `/`. Canonical storage
and display use the qualified spelling when a publisher is present and the
plain name otherwise. The Morrow project owns `@morrow` and `@morrowlang`.

- **N-1.** Shorthand resolution lives in one package-identity layer
  (`morrow_package::identity`) and is used by `add`, `install`, `remove`,
  `update`, `search`, `pkg info`, `pkg download` and `pkg tree`.
- **N-2.** An explicit qualified request is never rewritten. If the exact
  identity is absent, resolution fails; it does not fall back to the other
  official namespace or to a legacy unqualified package.
- **N-3.** An unqualified request resolves to `@morrow/<name>` when only that
  official package exists, or to `@morrowlang/<name>` when only that one
  exists. If both exist, resolution fails with an ambiguity error listing both
  candidates. If neither exists, a legacy package with that exact unqualified
  name resolves to itself. Third-party packages are reachable only by their
  complete qualified name.
- **N-4.** `morrow add` stores the canonical identity as the manifest
  dependency key (TOML-quoted when it contains `@` or `/`). `install` resolves
  hand-written shorthand keys and stores canonical identities in `morrow.lock`.
  If a manifest contains two spellings that resolve to the same package,
  `install` fails instead of creating a duplicate. Version requirements,
  sources, hashes and commits are unchanged.
- **N-5.** `remove` matches an exact manifest key first, then resolves shorthand
  against existing dependency keys and reports ambiguity. `update` accepts
  shorthand package filters, writes updated dependencies under canonical names,
  and reports ambiguity when a filter matches more than one package. `search`
  matches canonical names: an unqualified query finds packages in both official
  namespaces, while a qualified query restricts results to that namespace.
- **N-6.** Cache and local-registry filenames use a deterministic safe stem:
  legacy names are unchanged; qualified identities percent-encode `@` and `/`
  (for example `@morrowlang/raylib` becomes `%40morrowlang%2Fraylib`). A
  qualified identity can never create or escape a cache subdirectory.
- **N-7.** In `morrow.lock`, `name` is always the canonical identity. Shorthand
  and fully qualified requests for the same package produce the same lock
  entry and the same cached archive bytes.
- **N-8.** A dependency already locked under an unqualified legacy identity
  keeps that identity when an official package with the same short name appears
  later. `install` and `update` do not silently migrate it; `morrow add` reports
  a conflict and leaves the existing dependency unchanged. An explicit
  qualified request is the only way to select the official package, and
  removing the legacy dependency is required before adding it under the same
  unqualified name.

## 26.5 Headers and documentation

A generated header `headers/<name>.mh` is JSON with this schema:

```json
{
  "format": 1,
  "package": { "name": "math", "version": "1.0.0", "kind": "library" },
  "items": [
    {
      "name": "add",
      "kind": "fn",
      "signature": "fn add(a: Int, b: Int) -> Int",
      "docs": {
        "summary": "Adds two numbers.",
        "params": {
          "a": { "ty": "Int", "text": "First number." },
          "b": { "ty": "Int", "text": "Second number." }
        },
        "returns": "The sum.",
        "since": "1.0.0"
      },
      "deprecated": false
    }
  ]
}
```

Generation rules:

- **H-1.** Only public items appear. Every public function, constant, record and
  enum has a signature and a kind. A public `extend` contributes each method as
  `Type.method`, with its own docs.
- **H-2.** Documentation comes from a JSDoc block (`/** ... */`) immediately
  before an item or from `///` lines. Supported tags: `@param {Type} name - text`,
  `@returns`, `@throws`, `@example`, `@deprecated`, `@since`, `@see`, `@type`,
  `@author` and `@internal`.
- **H-3.** Attribute-style docs are also read from `@doc("...")`,
  `@param(name, "...")` and `@returns("...")` on the item. They do not duplicate
  the declaration; the signature is always taken from the AST.
- **H-4.** A documented parameter or return type that contradicts the
  declaration produces warning `D001`; so does a documented parameter name that
  does not exist. Unknown tags are ignored; they do not fail the build.
- **H-5.** Headers and documentation are copied into the `.mpk`; a consumer does
  not need the original source to read them.
- **H-6.** `morrow doc --json` emits a header. `morrow doc --from-header FILE`
  renders a header without source. The LSP and DAP integration in
  [15](15-tooling.md) are design sketches; they do not consume headers yet.
- **H-7.** The documentation is **not** executed and does not affect runtime.

## 26.6 CLI plugins

A plugin is an external program with `plugin.toml`:

```toml
[plugin]
name = "wasm"
version = "0.2.0"
api = 1
entry = "bin/morrow-wasm"
description = "WebAssembly build and run commands"
permissions = ["project-read", "project-write"]
```

The stable extension contract is:

- the plugin is a child process, never code loaded into the CLI;
- `morrow <plugin> <args...>` runs `entry` with those arguments;
- the working directory is the project directory;
- environment:

```text
MORROW_PLUGIN_API=1
MORROW_PLUGIN_NAME=<name>
MORROW_PROJECT_DIR=<absolute project path>
MORROW_PERMISSIONS=<comma-separated granted permissions>
```

- exit status is passed through; a signal exit becomes a non-zero status;
- `plugin.api` must equal the CLI API version (currently 1) before execution;
- every declared permission must appear in the project manifest's
  `[plugins] grant = [...]`, or the command is refused;
- installation only copies files. It never executes the entry;
- discovery order is `MORROW_PLUGIN_HOME` (colon-separated), then
  `$HOME/.morrow/plugins`, then `./.morrow/plugins`; duplicate names are an
  error, not a silent override;
- installed commands appear in `morrow help` and `morrow plugin list`.

Commands:

```text
morrow plugin list
morrow plugin install DIR|FILE.mpk [--force]
morrow plugin remove NAME
morrow plugin info NAME
morrow add --dev --path DIR
```

**Security boundary.** Permission checks are explicit CLI policy, not an
operating-system sandbox. A plugin runs with the user's authority. The contract
is suitable for trusted development tools; running untrusted native code needs
an external sandbox. This is the same trust model as [13](13-security.md): the
CLI checks declarations, the OS is responsible for enforcement.

## 26.7 Registry and publishing

The client supports a **local registry** (a directory of immutable `.mpk`
files) and **HTTP(S) registries** with the `/api/v1` API described in §26.12.

```text
morrow publish . --registry ./registry
morrow search graphics --registry https://registry.example.org
morrow add graphics --registry https://registry.example.org
```

Rules:

- **R-1.** A published `<safe-name>-<version>.mpk` is immutable. Re-publishing
  the same version is refused. `<safe-name>` is the legacy name unchanged or
  the percent-encoded qualified identity from N-6. Registries match packages by
  the canonical `package.name` in the archive manifest, not by filename.
- **R-2.** `morrow publish --dry-run` builds and verifies the package without
  writing to a registry.
- **R-3.** Accounts, tokens, ownership, yanking with a reason, private packages,
  reports and network fetching are implemented in `morrow-registry` and in the
  hosted Worker (`hosting/`). A transparency log and a vulnerability database
  are design requirements, not current features.
- **R-4.** Every registry must use the same `.mpk` bytes and the same package
  manifest. It must not become a second package format.
- **R-5.** Signatures are detached `morrow-signature-v1` records over format,
  name, version and archive SHA-256 (see §26.12). The archive header flags stay
  reserved; signatures never change entry hashes.

Registry rules:

- immutable versions and yanking with a reason (implemented);
- SHA-256 content addressing, a lockfile with hashes, and reproducible builds
  (implemented);
- signatures over the archive SHA-256 (implemented); a transparency log is not;
- public, private and organization-owned packages (implemented); dependency
  confusion is limited by making the registry part of package identity, while
  official namespace shorthand and fully qualified `@publisher/name` requests
  are implemented centrally; hosted registry namespace provisioning and
  ownership policy for arbitrary publishers remain design work;
- capability auditing and a vulnerability database are still design work;
- source packages and compiled `.mpk` packages distributed separately, never
  bundled into the compiler by default.

## 26.8 Build scripts and sandboxing

There is no `build.rs` equivalent in the format or the client. Generators are
planned as `[build]` entries and must run under the sandbox rules of
[08](08-comptime.md) and [13](13-security.md). The current `morrow package`
command only reads files and runs the trusted compiler; it does not execute
package-provided build code. This is a deliberate safety property, not an
omission.

## 26.9 Four execution models

- **Interpreter**: runs source directly; packages are not needed.
- **Native**: builds one `.morrow` file or project source; packaged native
  libraries are selected by platform when FFI exists.
- **Bytecode + VM**: `.mpk` contains `bytecode/main.mbc` or `bytecode/lib.mbc`;
  `morrow vm app.mpk` validates the package, reads the image and runs it through
  the normal VM loader.
- **Fused**: a fused executable embeds the same image and its assets; package
  resources can be copied into the image or read through the `Assets`
  capability. The fused binary itself stays a single file.

A package does not bypass the image format or the checker. Any `.mbc` extracted
from a package goes through the same version, checksum, structure and asset
validation as a standalone image.

Today only the bytecode model consumes a `.mpk` directly (`morrow vm app.mpk`).
Fused resource ingestion, native-library selection and package linking depend on
FFI and header import and are not implemented; packaging those artifacts does
not make them executable.

## 26.10 Resource efficiency

- Lazy: header, manifest and index only until an entry is requested.
- Deduplicated: identical content shares one payload range.
- Selective compression: already-compressed data is not inflated and re-deflated.
- Cached: `morrow install` stores validated archives under `.morrow/packages/`.
- Not bundled: runtime packages do not include development dependencies,
  compiler source, or unused toolchains.
- Deterministic: sorted entries, no timestamps, fixed-width integers.

## 26.12 Implementation status in v0.5

This section records which parts of this chapter the reference toolchain
implements now. Where it conflicts with older design text above, this section
describes the shipped behavior.

Implemented and tested:

- `.mpk` format 1.0 with deterministic output, SHA-256 hashes, DEFLATE, content
  deduplication, lazy entries and safe extraction (`morrow-package`).
- All four package kinds, repository metadata (`authors`, `keywords`,
  `categories`, `homepage`, `repository`, `documentation`, `private`) and
  semantic version validation.
- `morrow pkg` commands for add, remove, install, update, tree, search, info,
  download, publish, verify, keygen, sign, yank, owners, report, register,
  login, logout, whoami and token management. Top-level aliases remain.
- Dependencies from path, git (`rev`, `tag`, `branch`) and registry sources;
  `morrow.lock` with archive SHA-256 and git commit pins; a shared cache and
  `--offline` installation. Resolution covers the root manifest's direct
  dependencies; transitive dependencies are recorded in package metadata but
  not installed automatically.
- Ed25519 detached signatures (`morrow-signature-v1`) over format, name,
  version and archive SHA-256. The registry verifies and returns signatures;
  installation verifies archive hashes and registry signatures.
- A self-hosted HTTP registry (`morrow-registry`, `morrow registry serve`) with
  `/api/v1` for accounts, tokens, organizations, packages, search, downloads,
  owners, yanking, reports and toolchain metadata. Passwords use
  PBKDF2-HMAC-SHA256, tokens are stored hashed, versions are immutable, and
  private packages require an authorized token.
- Declarative toolchains (`toolchain.toml`): kinds `morrow`, `native`, `script`
  and `hybrid`; compiler, VM, linker, assembler and SDK declarations; host and
  target checks; `execute` plus project `[toolchain] grant` enforcement;
  project pins; install from directory, `.mpk` or registry package name.
  Compilers follow `<source> -o <output> --target <target>`; VMs follow
  `<image.mbc> [program args...]`.
- External-command plugins (`plugin.toml`, API version 1, `[plugins] grant`,
  no execution on install).
- The static website in `website/` and generated documentation/API data.
- A hosted website and registry API on FreeBuff Sites (`hosting/` Worker with
  D1 metadata and R2 archives) at <https://morrow-mp0kh0.freebuff.site>. It
  implements the same `/api/v1` routes as `morrow-registry`; Node tests cover
  the `.mpk` reader, signatures and the full HTTP API.

Still design or not implemented:

- A managed registry service beyond the FreeBuff Sites deployment: custom
  domains, email delivery, a vulnerability database and transparency logs.
- Registry-side vulnerability scanning. The self-hosted server has no built-in
  TLS termination or CDN; run it behind a TLS proxy.
- Compiler import of `.mh` headers or `.mpk` libraries; FFI and native-library
  binding generation.
- Build scripts/code generators from packages, and OS sandboxing for plugins or
  toolchains. Permission checks are CLI policy, not an OS sandbox.
- Full multi-version semver graph solving (one version per dependency name in a
  project) and transitive installation of dependencies.


## 26.11 What is not implemented

- A managed registry service beyond the FreeBuff Sites deployment (custom
  domains, email delivery, a vulnerability database).
- Provenance and transparency logs.
- OS sandboxing for plugins or build scripts.
- Compiler import of `.mh` headers or `.mpk` libraries; DAP consumption.
- C interoperability (`extern`) and native-library binding generation.
- Build scripts and code generators from packages.
- Full semver graph solving with multiple major versions.
- Package extraction to a directory as a first-class command (the library
  exposes extracted reads; the CLI builds and inspects archives).

These limits are repeated in `IMPLEMENTATION_STATUS.md`. Commands that need an
unimplemented feature fail with a clear message instead of pretending to
succeed.
