# Project organization, packages and imports

Morrow has three OOP organization modes and one module system. You choose a
mode per project in `morrow.toml`; the default is `hybrid`.

```toml
[package]
name = "game"
version = "0.1.0"
kind = "application"

[language]
oop_mode = "hybrid"   # "project", "file" or "hybrid"
```

| Mode | Cross-file discovery | Logical `package` | Explicit imports | File globs |
|---|---|---|---|---|
| `project` | Yes, project-wide | Yes | Optional, and useful for clarity or collisions | Yes |
| `file` | No | No (`T014`) | Required for declarations in another file | Yes, direct child files only |
| `hybrid` (default) | Yes, project-wide | Yes | Optional; explicit imports win over discovery | Yes |

`morrow check`, `morrow run`, `morrow test` and `morrow lsp` follow the selected
mode. An unknown value is a manifest error that lists the valid values. All
modes keep the same meaning for records (`type`), enums, `extend` methods,
constructors, generics and visibility. Morrow still has no inheritance;
`class`, `data class` and `type` share one value-type model, and `extend` adds
methods. See [types-and-classes.md](types-and-classes.md).

## Project-oriented OOP

Project OOP resembles Kotlin, Java and Haxe organization: exported declarations
are discovered across the project without imports, and logical packages add
names and organization. Explicit imports still work.

```morrow
// src/entities/player.morrow
package game.entities

pub type Player = { pub health: Int }
pub fn playerName() -> Text = "player"
```

```morrow
// src/main.morrow
package game

fn main() {
    let player = Player { health: 100 }
    print("${playerName()}: ${player.health}")
}
```

`pub` and `pub(package)` declarations are candidates for discovery; private
declarations stay in their file. Discovery order is deterministic (sorted by
package/module name). Use `import game.entities as entities` and
`entities.Player` when two packages share a name or when an explicit dependency
is clearer.

## File-oriented OOP

File OOP follows an explicit dependency model like C++ source/header files.
Declarations in another file are available only after an explicit file import.

```morrow
// src/entities/player.morrow
pub type Player = { pub health: Int }
```

```morrow
// src/main.morrow
import entities.player

fn main() {
    let player = Player { health: 100 }
    print(player.health)
}
```

A `package` declaration in file mode is an error (`T014`). File imports list
explicit dependencies; globs reduce boilerplate without turning discovery on:

```morrow
import entities.{player, enemy, npc}
import entities.*
```

`entities.*` imports every direct `.morrow` file in `src/entities/` (sorted by
path), never nested subdirectories, and never the importing file. A subdirectory
package such as `entities/ai/behaviour.morrow` needs `import entities.ai.*` or an
explicit `import entities.ai.behaviour`. File globs create plain file
dependencies; they do not add project-wide discovery.

## Hybrid OOP

Hybrid is the default. Project-wide declarations, explicit file imports,
logical packages, namespace aliases, selected imports and globs are all
available together.

- Local declarations win over everything.
- Explicit imports win over project-wide discovery for the same name.
- Discovery never silently overrides an imported or local name.
- Ambiguity between packages is reported (`T013`) instead of choosing a winner.
  Qualify the name or add an explicit import.

## Logical packages

A `package` declaration names a logical package, not a directory:

```morrow
package game.entities

pub type Player = { pub health: Int }
pub type Enemy = { pub damage: Int }
```

- Put at most one `package a.b` before the file's items (P0017 otherwise).
  `@file:` attributes may come before it.
- A package can span several files in any directories. Files without a package
  use their file module path (`entities.player`).
- Package APIs merge exported declarations. Conflicting duplicates in one
  package are ambiguous and report `T013` on unqualified use.
- Packages exist in `project` and `hybrid` modes only.

## Import syntax

Both `use` and `import` are accepted and mean the same thing.

| Import | What it does |
|---|---|
| `import entities.player` | Exposes visible declarations of the file module unqualified; the first path segment also names the module. |
| `import entities.player as p` | Namespace alias only: use `p.Player`; bare `Player` is not exposed. |
| `import game.entities` | Exposes visible declarations of the logical package unqualified. |
| `import game.entities as entities` | Namespace alias: use `entities.Player`, `entities.playerName()`. |
| `import game.entities.Player` | Selected declaration: exposes only `Player` unqualified. |
| `import game.entities.*` | Package glob: every visible declaration of the package. |
| `import entities.*` | File glob in a file/package directory: direct `.morrow` children only. |
| `import entities.{player, enemy}` | Multiple file modules in one import. |
| `import game.entities.{Player, Enemy}` | Multiple selected declarations in one import. |
| `import game.{entities, systems}.*` | Group glob: applies `*` to each group item. |
| `import game.{entities as ent, systems as sys}` | Per-item namespace aliases. |

Rules and diagnostics:

- Package paths take precedence over file paths in `project` and `hybrid`.
  Matching uses the longest module/package prefix and does not use capitalization
  heuristics.
- A group-level alias such as `import game.{entities, systems}.* as g` is
  rejected (`P0020`); alias each item. Selected declarations cannot be aliased
  directly; alias the package instead.
- `import game.entities.Player` imports a selection; bare `import game.entities`
  imports package contents unqualified. Use `as entities` for a namespace.
- `std` imports are accepted and ignored for compatibility. `crate` imports
  report `M010`.
- Missing modules, members or empty globs report `T006`.
- File globbing and package globbing are different: package globbing imports a
  package's declarations across its files; file globbing imports direct child
  source files and their module APIs. Both follow visibility and are sorted.

## Visibility and ambiguity

| Declaration | Visible in |
|---|---|
| no modifier | The current file only |
| `pub(package)` | The current logical package (or current default package) |
| `pub` | Any importer of the file, package or dependency |

Visibility applies to explicit imports, aliases, qualified package paths and
globs. Hidden access reports `T012`. External dependencies export `pub`
declarations only.

Unqualified names resolve in this order:

1. local declarations;
2. explicit imports;
3. project-wide discovery (`project`/`hybrid`);
4. explicit aliases or fully qualified package paths.

If two discovered packages expose the same name, unqualified use reports
`T013` with both origins. Use `pkg.a.value()` or `pkg.b.value()`, or add an
explicit import. Explicit import conflicts and duplicate aliases also report
`T013`.

A namespace alias does not expose bare type names: after
`import game.entities as entities`, write `entities.Player { health: 10 }`, not
`Player { health: 10 }`.

## Circular dependencies

Cycles within one logical package are legal: the package's files are merged
into one API and resolve together.

Cycles between distinct packages through explicit imports are error `M-1` and
print the cycle:

```text
error[M-1]: circular dependency between packages: pkg.a -> pkg.b -> pkg.a
```

Project-wide discovery adds no import edges, so packages can reference each
other through discovery without an import cycle. In `file` mode there are no
packages; mutual file imports are allowed, though they couple build order and
should be avoided in new code.

## Incremental behavior and tooling

Morrow has no persistent build cache. Each `morrow check`, `morrow run`,
`morrow test` or editor analysis reads current project files and recomputes the
affected file and package APIs in three deterministic passes. Editing an
imported file is visible on the next command.

The language server uses the same project loader and checker as the CLI:

- It reads `[language] oop_mode` and project sources under `src/`.
- It compares manifest and `.morrow` source stamps and reloads project modules
  when files change.
- Completion offers project-wide declarations only in `project`/`hybrid`, and
  respects explicit imports, selected declarations, aliases, globs, package
  visibility and ambiguous names.
- Hover, signature help, diagnostics and go-to-definition use the checker's
  resolved imports. Go-to-definition works for project files and package members.

Native, bytecode and fused `morrow build` include multi-file project sources,
and all three build the entry `src/main.morrow` by default when no file is given.
Bytecode and fused builds run the full module semantics: project-wide discovery,
logical packages, explicit file/package imports, aliases, selected declarations,
globs, and cross-file functions, constants, types and extensions. The direct
native build resolves multi-file project types, constants and unqualified
functions inside its documented core; features outside that core still report
`N001`. Bytecode builds reject C-library imports with an explicit message;
native builds link C libraries, and fused builds for C-library programs use the
native standalone executable with each dependency's library for the requested
target. Pure-Morrow `--fused --target NAME`/`--target all` builds compile
multi-file projects once to MPK and fuse with prebuilt MorrowVM runtimes.
Library packaging also packages one `src/lib.morrow`. Transitive dependencies
and go-to-definition inside external dependency archives or C headers are not
loaded.

## Realistic organization patterns

### Small project (Project OOP)

```toml
[language]
oop_mode = "project"
```

```text
src/
  main.morrow            package app
  model/player.morrow    package game.entities
  model/enemy.morrow     package game.entities
  systems/combat.morrow  package game.systems
```

`main.morrow` calls `Player`, `Enemy` and `fight()` directly. Add
`import game.systems as combat` only if a name collides or the dependency should
be explicit.

### Large project (Hybrid OOP, mixed styles)

```toml
[language]
oop_mode = "hybrid"
```

```text
src/
  main.morrow                 package app; imports subsystems explicitly
  entities/player.morrow      package game.entities
  entities/enemy.morrow       package game.entities
  entities/ai/behaviour.morrow package game.entities.ai
  systems/combat.morrow       package game.systems
  systems/inventory.morrow    package game.systems
```

Use package aliases (`import game.entities as entities`) at application edges
for readable qualified names, rely on project discovery for simple declarations,
and use `import game.systems.{Combat, Inventory}` inside packages. `pub(package)`
helpers stay hidden outside `game.systems`; `T013` catches accidental name
collisions.

See `examples/oop/` for runnable versions of all six patterns: `project`,
`file`, `hybrid`, `library` with `library-consumer`, `large` and `mixed`.

### Library project

```toml
[package]
name = "geometry"
version = "1.0.0"
kind = "library"

[language]
oop_mode = "hybrid"
```

```morrow
// src/lib.morrow
package geometry

pub type Rect = { pub width: Int, pub height: Int }

pub extend Rect {
    pub fn area(self: view Rect) -> Int = self.width * self.height
}

pub fn wider(a: Rect, b: Rect) -> Rect =
    Rect { width: a.width.max(b.width), height: a.height.max(b.height) }
```

Consumers use `use geometry` (unqualified) or `use geometry as g` (`g.Rect`).
Run `morrow package .` to build a library image and header/docs (the package
command packages `src/lib.morrow`; extra library source files are not included
yet). A runnable consumer is in `examples/oop/library-consumer/`:

```toml
[dependencies.geometry]
path = "../library"
```

```morrow
use geometry as geo

fn main() {
    let rect = geo.Rect { width: 3, height: 4 }
    print(rect.area())
}
```

### File-oriented project (explicit dependencies)

```toml
[language]
oop_mode = "file"
```

```morrow
// src/main.morrow
import entities.{player, enemy}
import systems.combat as combat

fn main() {
    let player = Player { health: 10 }
    let enemy = Enemy { damage: 2 }
    print(combat.resolve(player, enemy))
}
```

Every cross-file dependency appears in an import. `import entities.*` lists
all direct files in `entities/` without enabling project-wide lookup.

## Migration between modes

- **Introducing packages in project/hybrid:** add `package game.entities` at
  the top of the relevant files. Directory layout does not need to change.
- **File → Hybrid:** switch `oop_mode` to `hybrid` (or remove `[language]`).
  Existing file imports keep working; remove imports gradually and add packages.
  Run `morrow check` and review any new `T013` ambiguity diagnostics.
- **Project → File:** add explicit imports for every cross-file declaration and
  remove every `package` declaration (`T014` otherwise). File globs help keep
  import lists short.
- **Any → Hybrid:** set `oop_mode = "hybrid"`. Explicit imports still win over
  discovery, so mixed codebases migrate file by file.
