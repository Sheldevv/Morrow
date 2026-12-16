# Migration notes

## From 0.4 to 0.5

- **Project toolchain template changed.** `morrow new --toolchain NAME` now
  creates a declarative toolchain project with `toolchain.toml` and a
  `kind = "toolchain"` package manifest, not a `plugin.toml` template. Existing
  plugins keep working with `plugin.toml` and `morrow plugin ...`; they are not
  toolchains. To migrate a tool, keep it as a plugin or rewrite its manifest as
  `toolchain.toml` with `[compiler]`/`[vm]` components.
- **Lockfile format.** `morrow.lock` entries now include the archive `sha256`,
  source prefixes (`registry+URL`, `git+URL`, `path+...`), optional `commit` for
  git dependencies and optional `dev = "true"`. Run `morrow pkg install` to
  rewrite an older lockfile in the new form.
- **Dependency commands.** `morrow install`, `morrow add`, `morrow remove`,
  `morrow update`, `morrow publish` and `morrow search` remain as top-level
  aliases. Their full form is now `morrow pkg <command>`. `morrow pkg install`
  resolves runtime and development dependencies; `--offline` uses only the
  lockfile and caches.
- **Registry publication.** `morrow publish --registry ./dir` still works with
  a directory. For HTTP registries, register or log in first with
  `morrow pkg register` / `morrow pkg login` and pass `--registry URL` or save
  a default registry. Publishing requires a token and versions are immutable.
- **Signatures.** Signing is optional. `morrow pkg publish . --sign KEY` and
  `morrow pkg verify FILE --signature FILE` add Ed25519 signatures over the
  package name, version and archive SHA-256. Unsigned packages still install.
- **Package manifest metadata.** New optional fields are `authors`, `keywords`,
  `categories`, `homepage`, `repository`, `documentation` and `private`.
  `package.version` must now be a semantic version. Git dependencies may add
  `rev`, `tag` or `branch`.
- **Dependencies declared in a manifest.** A version requirement such as
  `^1.0` is now resolved against an HTTP registry or a local registry directory.
  Path and git dependencies are packaged on `morrow pkg install`. Transitive
  dependencies are not installed automatically yet.
- **Web and release assets.** There is no change to the `.mbc` or `.mpk` format
  version; both stay compatible with 0.4 archives. New standalone binaries are
  `morrowvm` and `morrow-lsp`.

---

# Migrating from Morrow v0.1

The redesign is a breaking change. This guide lists each change, why it was
made, and how to convert a program. The old programs are kept in
[`examples/v0.1/`](examples/v0.1/).

## Quick reference

| v0.1 | Redesigned | Notes |
|---|---|---|
| `shape: &Point` | `shape: view Point` | `&T` is still accepted, but the formatter and docs use `view T` |
| `fn f(self: &Point)` | `fn f(self: view Point)` | Read-only borrow |
| `fn f(self: mut Point)` | unchanged | Write borrow |
| `Option<Text>` | `Text?` | Both spellings check the same type |
| `0..<n` | `0..n` | Exclusive range |
| `0..=n` | unchanged | Inclusive range |
| `List.of(1, 2, 3)` | `[1, 2, 3]` | `List.of` still works |
| `Point { x: 1, y: 2 }` | `{ x: 1, y: 2 }` | The named form still works; a literal converts when fields match exactly |
| `counts.get("a")` | `counts["a"]` | Map index returns `Option`, so `counts["a"] ?? 0` is the short form |
| `catch (e) { ... }` | `catch { ... }` or `catch (e) { ... }` | The binding is optional |
| `arr |>` | `arr \|> f` | See the pipeline forms below |

## Records and maps

An object literal is always a record. Quotes do not change its kind:

```morrow
let user = { "name": "Ada", age: 36, active: true }
```

Use a map for keys that are not fixed in the source:

```morrow
var scores = map { "Ada": 42, "Grace": 51 }
scores["Linus"] = 37
```

A record converts to a declared `type` only at a typed boundary and only when
the field names and types match exactly. Extra or missing fields are errors.
The value does not gain nominal identity by having the same shape; the
annotation is what gives it that identity.

## Pipelines

These three forms are different:

```morrow
values |> sum              // sum(values)
values |> clamp(0, 10)     // clamp(values, 0, 10)
values |> .map(double)     // values.map(double)
values |> obj.m(a)         // obj.m(values, a)
```

`|>` is left-associative, runs left to right, and binds tighter than `catch`
and looser than `??`. Collection calls stay eager.

## Option and JSON

`None` in a record field is omitted when encoded; `Some(Json.Null)` writes
`null`; a standalone `None` writes `null`. Decoding a missing field uses its
default; an explicit `null` is `None` for ordinary types and `Some(Json.Null)`
for `Json?`.

```morrow
type User = { name: Text, email: Text? = .None }

let user = Json.decode<User>(text)?
let email = user.email ?? "no email"
```

There is one JSON API: `Json.parse`, `Json.stringify`, `Json.encode`,
`Json.decode<T>`, `Json.Null`, and the accessors `has`, `text`, `int`, `float`,
`bool`, `array`, `object`, `at`, `require`. The old lowercase `json.parse` and
the `Value` type are gone. Duplicate object keys are rejected, not resolved by
last-wins. Numbers keep their source spelling, so a large integer survives a
round trip.

## Throwing calls

A call to a `throws` function has its ordinary return type, not `Result`. The
failure is a signal that the caller must declare or catch:

```morrow
fn parsePort(text: view Text) -> Int throws ConfigError { ... }

fn main() throws ConfigError {
    let port = parsePort("8080")       // Int, not Result<Int, ConfigError>
    let bad = parsePort("x") catch { 0 } // caught in place
}
```

A function that does not declare `throws ConfigError` must use `catch`. `?` is
only needed for an explicit `Result`; on a throwing call it is a harmless
pass-through. `Result<T, E>` remains available as an ordinary explicit type:

```morrow
fn find(name: view Text) -> Result<User, LookupError> { ... }
let user = find("Ada")?
```

Function values carry their error set: `fn() -> Unit throws ConfigError`. A
function with fewer errors fits a wider function type; parameters and return
types must match exactly. There is no automatic `Into`/`From` wrapping in v0.2:
add the callee's error to the caller's `throws` list.

## Iteration

`for item in items` binds an immutable copy. A write to the binding, or to a
field of the copy, is an error. Use `for mut` when the collection itself must
change:

```morrow
for mut item in items {
    item.value += 1
}
```

`for mut` works on a `List` or a fixed array held in a mutable place. It writes
each element back after the body, including `continue`, `break`, `return` and an
error. A map, range or text is read-only iteration. Do not change the length of
the collection inside the loop; that is rejected (`M030`) because it would make
the index meaningless. A change through an index also works:

```morrow
for index in 0..items.len() {
    items[index].value += 1
}
```

## Not supported yet

`shape` was removed from v1, and an inline record type in a signature is not
v0.2 syntax; use a named `type`. `is` is absent; use `match`. Traits,
monomorphised generic functions, regions, a full borrow checker, lazy iterators,
modules, FFI and the native backend are not implemented. `morrow` reports this
instead of pretending; see [`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md).

## What did not change

Brace blocks, optional semicolons, `let`/`var`/`const`, `fn`, `type`, `enum`,
`extend`, `match`, `throws`/`?`, contracts, capabilities, `@test`, and the
CLI commands. Programs that do not use borrows, `List.of`, or ranges run
unchanged.

## Migrating to v0.3

v0.3 adds execution models and one correctness fix: an integer literal no longer
adapts to `Float` in a `Float` context. Write `1.0` or convert explicitly. Other
than that, no language construct was removed or renamed, so a v0.2 program keeps
working under `morrow run`, `morrow vm` and fused builds.

| v0.2 habit | v0.3 | Why |
|---|---|---|
| `morrow run app.morrow -- one two` | `morrow run app.morrow one two` | Trailing arguments now go to the program; `--` is still accepted |
| No native build | `morrow build app.morrow -O2 -o app` | New C11 native backend, scalar core |
| No bytecode | `morrow build --bytecode app.morrow -o app.mbc` | New versioned image; run it with `morrow vm` |
| No fused distribution | `morrow build --fused app.morrow --assets assets -o app` | One file, includes the VM and embedded assets |
| Reading files for bundled data | `fn main(assets: Assets)` with `assets.readText("name")` | Embedded resources are read-only and never touch the filesystem |
| `let x: Float = 1` | `let x: Float = 1.0` | Numeric literals do not adapt implicitly |

A native build refuses a program outside its documented core with `N001`. That
is not a regression in the language: use `morrow run`, `morrow vm` or
`morrow build --fused` for the full current language. See
[spec/25](spec/25-execution-models.md).


## Migrating to v0.4

v0.4 adds the ecosystem. It does not remove or rename any language construct, so
existing programs still run and build.

| v0.3 habit | v0.4 | Why |
|---|---|---|
| One file, no manifest | `morrow package` needs a project with `morrow.toml` | Packages carry metadata, headers, resources and dependencies |
| `morrow doc` lists names | `morrow doc` renders Markdown; `--json` emits `.mh` | API headers are machine-readable |
| No dependencies | `morrow add --path ../lib`, then `morrow install` | Local path dependencies and `morrow.lock` |
| No packaging | `morrow package .` produces `<name>-<version>.mpk` | Versioned package container, not ZIP |
| No plugins | `morrow plugin install DIR`; add `[plugins] grant = [...]` | Plugins are separate executables and need explicit permissions |

A new project manifest now declares `kind = "application"`. Existing manifests
without `kind` keep working and default to `application`. v0.4 had no hosted
registry, package signatures, header import or FFI; v0.5 adds the registry, the
hosted website and package signatures. Header import and FFI remain future work.
