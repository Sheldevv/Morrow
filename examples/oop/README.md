# OOP organization, packages and import examples

Each directory is a complete project with its own `morrow.toml`. Run the
examples from the repository root after `cargo build` and use
`./target/debug/morrow` (or `morrow` on `PATH`).

| Project | Mode | Shows | Expected output |
|---|---|---|---|
| [project/](project/morrow.toml) | `project` | Project-wide discovery and logical packages (`game.entities`, `game.systems`) | `Ada (10)` then `7` |
| [file/](file/morrow.toml) | `file` | Explicit file imports, a brace group, a file glob and `pub` declarations | `Ada` then `7` |
| [hybrid/](hybrid/morrow.toml) | `hybrid` | Packages, a namespace alias, selected imports, a package glob and `pub(package)` helper | `Ada: 10` then `7` |
| [library/](library/morrow.toml) | `hybrid` | A library project with a logical package, `pub extend` and a public function | packaged as `geometry` 1.0.0 |
| [library-consumer/](library-consumer/morrow.toml) | `hybrid` | An application importing the library example through a path dependency with `use geometry as geo` | `12`, `5`, `4` |
| [large/](large/morrow.toml) | `hybrid` | Several packages, a nested AI package, a package-wide helper and aliases at application edges | `Ada (10)`, `12`, `1` |
| [mixed/](mixed/morrow.toml) | `hybrid` | Legacy file-organized modules with explicit file imports next to package-organized modules | `== morrow ==` then `21` |

```bash
cd examples/oop/project && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/file && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/hybrid && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/large && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/mixed && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/library-consumer && ../../../target/debug/morrow run src/main.morrow
cd examples/oop/library && ../../../target/debug/morrow package . -o geometry-1.0.0.mpk
```

`morrow check` checks all project files in the selected mode, including package
members that the entry file does not import, so every project file must satisfy
its own mode rules. For example, the `file` project imports the entity types in
`src/systems/combat.morrow` explicitly.
