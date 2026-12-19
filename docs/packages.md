# Packages and dependencies

Morrow has one package format for everything it distributes.

- `.mbc` is Morrow bytecode: a portable image for MorrowVM.
- `.mpk` is a Morrow Package: a versioned archive with a manifest, metadata,
  code, resources, headers, documentation and integrity hashes.

The package subsystem is implemented in the `morrow-package` crate and the
`morrow pkg` commands. `morrow-registry` stores and serves packages over HTTP.
The format is defined in [spec/26](../spec/26-ecosystem.md).

## The four package kinds

| Kind | Manifest value | Typical contents |
|---|---|---|
| Application | `application` | `bytecode/main.mbc`, assets, generated docs |
| Morrow library | `library` | `bytecode/lib.mbc`, generated header `headers/<name>.mh`, docs, README |
| Morrow C library | `native-library` | Platform native libraries, optional Morrow source compiled to `bytecode/lib.mbc`, C/Morrow headers, docs |
| Toolchain | `toolchain` | `toolchain.toml`, compiler and VM components, SDKs, native binaries |

All four use the same archive, registry API, search, ownership and signature
rules.

## Archive format

An `.mpk` file is a custom container, not a ZIP file:

- Magic `MORROWPK` with a 160-byte header and a format version (1.0).
- A TOML manifest and an offset-indexed entry table.
- SHA-256 hashes for the manifest, the entry index, each entry and an internal
  package hash.
- Per-entry DEFLATE for compressible data; already compressed files are stored.
- Content deduplication between identical entries and deterministic output for
  the same input.
- Lazy entry reads: `morrow inspect --list` does not decompress every entry.

There are two different hashes and they must not be confused:

1. The **package hash** (`PackageReader::package_hash_hex`) is an internal
   checksum over the archive with the hash field zeroed. `inspect --verify`
   checks it.
2. The **archive SHA-256** (`sha256` in the registry, lockfile and signatures)
   is the SHA-256 of the whole `.mpk` file as distributed. `morrow pkg verify`
   and the registry use this value.

Archives never run code while they are installed. Extraction rejects absolute
paths, `..` components and escaping paths; `morrow inspect` and the registry
read entries through validated relative paths.

## Project manifest

```toml
[package]
name = "geometry"
version = "1.2.0"
kind = "library"
description = "Rectangles, areas and scaling"
license = "MIT"
authors = ["Ada Lovelace"]
keywords = ["geometry", "math"]
categories = ["math"]
homepage = "https://example.org/geometry"
repository = "https://github.com/example/geometry"
documentation = "https://example.org/geometry/docs"
private = false

[dependencies]
units = "^1.0"
helpers = { path = "../helpers" }
upstream = { git = "https://example.com/lib.git", tag = "v2.0.0" }
internal = { version = "^0.3", registry = "https://registry.example.org", dev = true }
```

- `name` and `version` are required. `version` must be valid semantic version.
- `kind` defaults to `application`.
- `authors`, `keywords`, `categories`, `homepage`, `repository`, `documentation`
  and `private` are published as metadata and shown by the website.
- A dependency is a version requirement, a `path`, a `git` repository with an
  optional `rev`, `tag` or `branch`, or a registry-qualified entry. `dev = true`
  marks a development dependency.
- For a toolchain project, `[toolchain] use = "name@version"` pins a toolchain
  and `grant = [...]` grants its permissions. See [toolchains](toolchains.md).

Semantic version requirements follow Cargo-style rules. A bare version like
`1.2` means `^1.2`. Supported forms are `^`, `~`, `=`, `>=`, `<=`, `>`, `<`,
`*` and comma-separated comparators. Pre-release versions are only selected
when the requirement names a pre-release.

## Development workflow

```bash
morrow new --lib geometry             # create a library project
cd geometry
morrow check
morrow test
morrow package .                      # writes geometry-1.0.0.mpk and store/ docs
morrow inspect geometry-1.0.0.mpk --list --verify
morrow doc --json src/lib.morrow      # machine-readable API header
```

`morrow package` compiles the library to bytecode, generates public headers
(`headers/<name>.mh`), renders API documentation (`docs/<name>.md`), includes
the README and writes `<name>-<version>.mpk`. `morrow inspect PKG` shows
metadata; `--list` lists entries; `--verify` validates every hash.

For a `native-library` project, `morrow package` also compiles optional
`src/lib.morrow` helpers together with the generated C-header binding
declarations into `bytecode/lib.mbc`, beside the platform libraries and
headers. `metadata/package.toml` records the `bytecode` entry when the package
contains a Morrow module. Packages without Morrow source remain native-only
and keep the synthetic header declaration fallback. The dependency loader
always prefers real packaged bytecode; an invalid bytecode entry, a library
package without `bytecode/lib.mbc`, or a native-library package whose metadata
declares bytecode but omits the entry is an error that names the package and
entry instead of silently falling back to external-function stubs.

`morrow doc` reads JSDoc-style comments (`@param`, `@returns`, `@throws`,
`@example`, `@deprecated`, `@since`, `@see`, `@internal`) and attribute-style
tags.

## Importing a dependency

`morrow check`, `morrow run`, `morrow test` and `morrow lsp` load direct
dependencies from `morrow.toml` for `use` declarations. Path dependencies are
read from their directory; `.mpk` dependencies are read from the project cache
`.morrow/packages/<name>.mpk`, the shared cache, or downloaded from the registry
and cached when missing. `morrow lsp` does this when it starts and reloads when
`morrow.toml` changes.

```morrow
use geometry       // unprefixed: Rect, wider(...)
use raylib as rl   // prefixed: rl.InitWindow(...), rl.Vector2, rl.LIGHTGRAY
```

`use NAME` exposes public functions, types, enums, constants, variant paths and
public `extend` methods without a prefix. `use NAME as alias` exposes them only
through `alias.Name`. The API surface comes from `src/lib.morrow`, a `.mh`
header or C header declarations (typedef structs and unions, enums, `#define`
constants, function prototypes, parameters and attached comments). C function
bodies are not translated: calling one in the interpreter panics with an
explicit message until FFI exists.

Native `morrow build` links library imports, including C libraries. Bytecode
builds reject C-library imports with an explicit message. Fused builds for
C-library programs use the native standalone executable (`--fused` without
explicit targets, or explicit targets marked not VM-fused). Each target selects
the dependency's library from its matching `native/<platform>/` directory; if
that directory is missing, the build fails instead of linking another
platform's library. A matching C compiler or cross compiler is needed.
Pure-Morrow `--fused --target NAME`/`--target all` builds fuse with prebuilt
MorrowVM runtimes. Transitive dependencies are not loaded, and git
dependencies must be installed into the cache first.

## Package names and official shorthand

A package has one canonical identity:

- a **qualified name** `@publisher/name`, such as `@morrowlang/raylib`, or
- a **legacy unqualified name** `name`, such as `geometry`.

Each part uses letters, digits, `-`, `_` and `.`, with exactly one `/` in a
qualified name. The Morrow project owns two official namespaces: `@morrow` and
`@morrowlang`. Packages in those namespaces can be requested without the
namespace:

```bash
morrow add raylib            # resolves to @morrowlang/raylib when it exists
morrow add gui               # resolves to @morrow/gui when it exists
morrow add @morrowlang/raylib
morrow add @morrow/gui
```

The package manager applies one central resolution policy to `add`, `install`,
`remove`, `update`, `search`, `pkg info`, `pkg download` and `pkg tree`:

1. An explicit qualified name is preserved and never rewritten. If that exact
   package does not exist, the command fails; it does not fall back to another
   namespace or to a legacy package with the same short name.
2. An unqualified name resolves to `@morrow/<name>` if only that official
   package exists, or to `@morrowlang/<name>` if only that one exists.
3. If both `@morrow/<name>` and `@morrowlang/<name>` exist, resolution is
   **ambiguous**. The command fails and lists both qualified names. Use one of
   them explicitly.
4. If neither official package exists, an unqualified name resolves to a
   legacy unqualified package with that exact name. If that package also does
   not exist, resolution fails and lists the names that were tried.
5. Third-party packages are always addressed by their complete publisher
   name, for example `@acme/tool`. They are never selected by shorthand.

`morrow add raylib` writes the canonical key to `morrow.toml` (TOML quotes keys
containing `@` and `/`):

```toml
[dependencies]
"@morrowlang/raylib" = "^1.2.0"
"@morrow/gui" = { version = "^0.4.0", registry = "../registry" }
```

Install also accepts a hand-written shorthand key such as `raylib = "^1.2.0"`.
It resolves that key with the same policy and writes the canonical identity to
`morrow.lock`. If a manifest contains both a shorthand key and its canonical
spelling, `install` fails instead of creating a duplicate dependency.
`morrow remove` first matches an exact manifest key so existing dependencies
keep their identity; otherwise it resolves shorthand against existing
dependencies. `morrow update [PACKAGE...]` accepts shorthand filters, rewrites
updated dependencies under their canonical names, and reports ambiguity when a
shorthand filter matches more than one dependency. `search` matches canonical
names, so searching `raylib` shows `@morrowlang/raylib` and searching
`@morrow/gui` restricts the result to that namespace.

An existing dependency that is already locked under an unqualified legacy
identity keeps that identity if an official package with the same short name
appears later. `install` and `update` keep using the legacy package, and
`morrow add raylib` reports an identity conflict instead of silently migrating
the dependency. Remove the legacy dependency first if the official package is
intended.

## Adding and installing dependencies

```bash
morrow pkg add geometry                       # latest matching registry version
morrow pkg add geometry@1.2.0                 # exact version
morrow pkg add raylib                         # official namespace shorthand
morrow pkg add --dev geometry
morrow pkg add --path ../geometry             # local path dependency
morrow pkg add --git https://example.com/lib.git --tag v1.0.0
morrow pkg install                            # resolve, verify, cache, write morrow.lock
morrow pkg install --offline                  # use lockfile and caches only
morrow pkg remove geometry
morrow update                                 # refresh registry dependencies to newer versions
morrow update raylib                          # update one package by shorthand
morrow pkg tree [--json]
morrow pkg info geometry[@1.2.0] [--json]
```

The top-level aliases `morrow add`, `morrow remove`, `morrow install`,
`morrow update`, `morrow publish` and `morrow search` call the same code.

`morrow pkg add` edits `morrow.toml` and adds the dependency. It does not
install dependency packages globally; applications are not installed as a
side effect of adding a library.

`morrow pkg install` resolves every runtime and development dependency from
the project manifest:

- **Path dependencies** are packaged from their directory into
  `.morrow/packages/<name>.mpk`.
- **Git dependencies** are cloned with the system `git` command into the
  shared cache (`cache/git/<sha16>`), checked out at `rev`, `tag` or the tip of
  `branch` (or the default branch), and pinned to a full commit hash in
  `morrow.lock`. Later installs reuse the locked commit; `--offline` reuses
  the cached clone.
- **Registry dependencies** resolve their canonical identity, select the
  highest version that satisfies the requirement and is not yanked, download
  the `.mpk`, verify its archive SHA-256 and package hash, and cache it both in
  the project cache and in the shared user cache.

Each installed archive is written to `.morrow/packages/<safe-name>.mpk`; the
shared cache uses `cache/packages/<safe-name>-<version>.mpk`. For a legacy
unqualified name `<safe-name>` is the name itself. For a qualified identity it
is percent-encoded: `@morrowlang/raylib` becomes
`%40morrowlang%2Fraylib`, so a publisher name can never create or escape a
subdirectory. The same safe stem is used for archives published into a local
registry directory.

### Lockfile

`morrow.lock` records the exact resolution:

```toml
version = 1

[[package]]
name = "geometry"
version = "1.2.0"
source = "registry+https://registry.example.org"
sha256 = "0123456789abcdef..."

[[package]]
name = "upstream"
version = "2.0.0"
source = "git+https://example.com/lib.git"
sha256 = "..."
commit = "4f1c0a8..."

[[package]]
name = "helpers"
version = "0.3.0"
source = "path+../helpers"
sha256 = "..."
dev = "true"
```

Lockfile keys are canonical identities, so a dependency added as `raylib`,
`@morrowlang/raylib`, or hand-written shorthand all produce the same
reproducible lock entry:

```toml
[[package]]
name = "@morrowlang/raylib"
version = "1.2.0"
source = "registry+../registry"
sha256 = "..."
```

A locked registry or git dependency is only reused if its source and version
still satisfy the manifest. If the lockfile points to a missing cache entry
while `--offline` is set, install fails with a clear error.

**Current limit:** resolution is one level deep. `install` resolves the
dependencies declared in the root project. Dependencies declared inside a
dependency's own manifest are stored in its metadata and shown by the registry
and website, but they are not installed automatically yet.

**Current limit:** `morrow check`, `morrow run`, `morrow test` and `morrow lsp`
import direct project dependencies with `use` (Morrow libraries, `.mh` headers
and C header declarations; see [libraries.md](libraries.md)). Native builds
link C libraries, fused builds for C-library programs use the native standalone
executable, and bytecode builds reject them. Transitive dependencies are
recorded and installed only as described above, not loaded by `use`. This
is listed in [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md).

## Installation locations

1. **Project-local** (implemented): `.morrow/packages/*.mpk`, `.morrow/toolchains/`
   and `morrow.lock` inside the project. This is where dependencies for a
   project are installed. Vendoring by copying `.morrow/packages` is possible
   but there is no `vendor` command yet.
2. **Global user store** (implemented as a shared cache and toolchain store):
   the shared package cache is reused across projects so the same archive is
   not downloaded twice, and `morrow toolchain install` writes to
   `<morrow home>/toolchains/`.
3. **System-wide** (implemented for toolchain discovery): `morrow` also looks
   in system toolchain directories (`/usr/local/share/morrow`,
   `/usr/share/morrow` on Unix) when `MORROW_TOOLCHAIN_HOME` and user roots do
   not contain a toolchain. There is no system-wide package install command.

## Publishing and signatures

```bash
morrow pkg register --username alice --password '...' --registry http://127.0.0.1:8787
morrow pkg publish .                                  # to the saved default registry
morrow pkg publish . --dry-run                        # build and validate only
morrow pkg keygen -o alice.key                        # Ed25519 key pair, mode 0600
morrow pkg publish . --sign alice.key                 # attach a detached signature
morrow pkg sign geometry-1.0.0.mpk --key alice.key    # writes geometry-1.0.0.mpk.sig
morrow pkg verify geometry-1.0.0.mpk --public-key HEX
```

- `keygen` writes a private key file with the public key in its header and
  prints the public key in hex. `sign` writes a detached JSON signature file
  (`<file>.sig`, format `morrow-signature-v1`).
- A signature signs the exact text `format`, `name`, `version` and `sha256` of
  the archive. It proves who published that archive and that it was not
  changed afterwards.
- `publish --sign KEY` uploads the signature in the `X-Morrow-Public-Key` and
  `X-Morrow-Signature` headers. The registry verifies it, stores it with the
  version and returns it on download. `morrow pkg download` writes the
  signature next to the archive as `<file>.sig.json` when the registry has one.
- `morrow pkg verify FILE` checks the package's own hashes. With
  `--signature FILE` and optionally `--public-key HEX`, it also checks the
  signature against the archive SHA-256.
- Published versions are immutable: publishing the same version twice fails.
  Yanking a version (`morrow pkg yank NAME@VERSION --reason TEXT`) keeps it
  downloadable for existing lockfiles but excludes it from new resolution.
  Owners (`morrow pkg owners NAME --add USER`) can yank and manage a package.
- Private packages are visible only to owners, organization members and
  authenticated users with access.

## Package cache and offline installation

The shared cache lives under the platform cache directory described in
[installation](installation.md). Registry packages are stored as
`cache/packages/<safe-name>-<version>.mpk` (see the safe-name rule above);
git clones are stored under `cache/git/`. With `--offline`, install never opens
a network connection and works only from the lockfile, project cache, shared
cache and git cache. An unqualified dependency in an offline project resolves
from canonical lockfile entries or cached official packages using the same
precedence and ambiguity rules as an online install.

## Related guides

- [Registry API and self-hosting](registry.md)
- [Toolchains](toolchains.md)
- [Libraries and headers](libraries.md)
