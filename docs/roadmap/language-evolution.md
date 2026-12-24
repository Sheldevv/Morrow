# Morrow language evolution roadmap

Status: **living roadmap**. This file records the full language vision and the
planned path. It does not claim that a planned feature exists. The reference
implementation is described by [IMPLEMENTATION_STATUS.md](../../IMPLEMENTATION_STATUS.md);
when this roadmap and that file disagree, `IMPLEMENTATION_STATUS.md` is correct.

The standard-library part of the vision is in
[standard-library.md](standard-library.md). Status changes are recorded in
[progress.md](progress.md).

## Principles

- Preserve existing accepted decisions in [DECISIONS.md](../../DECISIONS.md) and
  `spec/`. Do not redesign a working feature without a reason.
- Do not use identifier capitalization as semantic information.
- Do not add syntax without defined semantics and useful diagnostics.
- Keep one front end. The interpreter is the semantic reference; bytecode VM,
  fused executables, WebAssembly, native C and `--fused-vm` must agree or refuse
  explicitly.
- Never mark a feature implemented because it parses. Implemented means working
  semantics, tests and documentation.
- Keep strict mode predictable. Leniency is explicit, scoped policy.

## Phases and milestones

The suggested milestones map to implementation phases. Dependencies are listed
per feature too.

| Phase | Milestone | Scope | Depends on | Exit condition |
|---|---|---|---|---|
| Phase 1 | A — Foundational syntax | Transparent aliases, built-in aliases, concise collection types, map disambiguation, variadic parameters, spread | Lexer/parser/checker, existing alias and collection model | Syntax is checked, tested, documented; no parser ambiguity |
| Phase 2 | D — Type system and OOP | Formal `Number` completion (native/FFI), unified declaration model, constructor generation, `extend`, struct-like attributes and C layout | Phase 1, leniency model, VM/native/FFI pipeline | One product model across all execution models or explicit documented refusal |
| Phase 3 | E — Organization and configuration | Project/File/Hybrid OOP modes, package/file globbing, leniency profiles, general attributes, official package shorthand | Phase 1, package manager, LSP project loader | Compiler, build and LSP behavior match; precedence and ambiguity rules tested |
| Phase 4 | B — Small standard-library improvements | `std.core`, `std.io`, `std.math`, `std.mem`, foundational `std.text`, implicit prelude formalization | Phase 1 type aliases/collections, capability model | Small pure/portable APIs with tests and docs; no unrelated native dependencies |
| Phase 5 | C — Everyday programming standard library | `std.collections`, `std.fs`, `std.data`, `std.time`, `std.sys`, `std.cli` | Phase 4 prelude, capability/runtime work | Capability-gated APIs; interpreter/VM/fused parity; explicit native support or `N001` |
| Phase 6 | F — Advanced standard library | `std.concurrent`, `std.net`, `std.crypto`, `std.reflect`, `std.debug`, `std.test`, `std.bench`, `std.db`, `std.media` | Runtime scheduler, FFI/ABI, reflection metadata, security review | Each module has a documented safety model and platform matrix |
| Phase 7 | G — GUI framework | `std.gui` core, widgets/layouts, events, native integration, custom rendering, CSS/Morrow theme engine, built-in themes | Phase 6 platform/windowing backend, optional feature-gated linkage | Modular toolkit; importing unrelated modules never links GUI dependencies |

Reason for ordering: finished Phase 1 syntax gives the standard library and type
system usable type and call forms. Existing accepted work already covers most of
Phase 1, Phase 2 and Phase 3; the tracker records that state instead of
restarting it.

## Phase 1 (Milestone A) — Foundational syntax

### Transparent type aliases

- **Description and purpose:** Name an existing type without creating a new
  nominal type. Make APIs readable and migrate spellings without casts.
- **Proposed syntax and examples:**

  ```morrow
  alias String = Text
  alias Integer = Int
  alias StringList = Text[]
  alias UserID = Int
  alias UserMap = {String: User}
  ```

  `type Name = Type` is also a transparent alias. `type Name = { ... }` remains
  a nominal product declaration when the braced body is a record.
- **Current implementation status:** Implemented, tested and documented.
  Chains resolve in any order; cycles report `T015`; aliases work for
  primitives, records, enums, distinct types, arrays, maps, optionals, tuples,
  function types, compound generic instances and constructors. Built-in aliases
  are `String = Text`, `Integer = Int`, `Boolean = Bool`, `Double = Float`.
  `Decimal` reports `T017` because no decimal arithmetic exists. User generic
  aliases (`alias Foo<T> = ...`) are parsed and rejected with `T090`.
- **Established design decisions:** D26 and `docs/types-and-classes.md`: an
  alias is identical to its target, never nominal. Capitalization is never
  consulted when classifying a braced body.
- **Unresolved questions:** User generic aliases depend on monomorphisation.
  Cross-file alias cycle detection is limited to the per-file/import graph; a
  full project-wide cycle report is unfinished. Decide whether generic type
  parameters on aliases are erased or monomorphised.
- **Dependencies:** Existing built-in aliases and type resolver; user generic
  types for generic aliases.
- **Planned phase:** Phase 1 for the implemented form; generic aliases in
  Phase 2 after user generic types.
- **Relevant tests and documentation:** `crates/morrow-cli/tests/language_expansion.rs`,
  parser and semantics tests, `docs/types-and-classes.md`, `spec/01-syntax.md`,
  `spec/02-types.md`.
- **Compatibility concerns:** Keep existing `type Name = Type` alias form and
  built-in aliases. Do not make aliases nominal. Do not add overly broad
  misleading built-in names.

### Concise collection type syntax

- **Description and purpose:** Short type spellings for dynamic arrays, fixed
  arrays, nested arrays, optional arrays, arrays of optional elements and maps.
  Keep the existing `List<T>`, `[T; N]` and `Map<K, V>` spellings.
- **Proposed syntax and examples:**

  ```morrow
  let dynamic: Int[] = [1, 2, 3]
  let fixed: Int[10] = ...
  let matrix: Int[][] = [[1, 2], [3, 4]]
  let maybeList: Int[]? = .None
  let optionalItems: Int?[] = [.Some(1), .None]
  let scores: {Text: Int[]} = map { "a": [1] }
  ```

  Suffixes bind left to right: `Int[]?` is `Option<List<Int>>`;
  `Int?[]` is `List<Option<Int>>`. `Int[][]` is a list of lists.
  `T[N]` is the fixed array `[T; N]`. `{K: V}` is `Map<K, V>` in type position.
- **Current implementation status:** Implemented, tested and documented for all
  listed spellings. Fixed lengths are non-negative integer literals in this
  version. Map/record disambiguation is implemented without capitalization
  rules.
- **Established design decisions:** D26, `spec/02-types.md`. After `type Name =`,
  a braced body is a record when the first entry is not a known type name; it
  is a map alias when it starts with a built-in or declared type/class/enum/
  alias. `alias Name = {K: V}` is always a map. In any other type position,
  braces always start a map type. Map keys are values at run time.
- **Unresolved questions:** Whether map keys should be restricted (the older
  spec table names `Text`/`Int` while the checker accepts more types in some
  paths); named constant lengths for `T[N]`; whether multidim indexing syntax
  `m[0, 1]` is ever added (currently `m[0][1]` only). Define dimension order
  explicitly in future documentation: the leftmost `[]` is the outermost
  dimension.
- **Dependencies:** Type resolver, parser lookahead for declared type names,
  generic `List`/`Map`/`Option` handling.
- **Planned phase:** Phase 1, implemented. Follow-ups in Phase 2 where type
  system rules need alignment.
- **Relevant tests and documentation:**
  `concise_array_and_map_types_resolve_to_existing_types`,
  `braced_type_bodies_use_declared_names_not_capitalization`,
  `crates/morrow-cli/tests/language_expansion.rs`, `docs/types-and-classes.md`,
  parser tests, `spec/02-types.md`, `spec/grammar.ebnf`.
- **Compatibility concerns:** Preserve generic spellings. Never switch a
  declaration between record and map based on capitalization. Do not silently
  change `Int[N]` to a runtime-length array.

### Generic functions and methods

- **Description and purpose:** Let functions and `extend` methods declare type
  parameters, infer them at calls, and allow explicit type arguments, so
  reusable helpers, collection code and callback-forwarding functions do not
  need one copy per type.
- **Proposed syntax and examples:**

  ```morrow
  fn identity<T>(value: T) -> T pure {
      return value
  }

  fn collect<A, B>(items: List<A>, f: fn(A) -> B) -> List<B> {
      return items.map(f)
  }

  type Holder = { values: List<Int> }

  extend Holder {
      fn replaceWith<T>(self: view Holder, value: T) -> (List<Int>, T) {
          return (self.values, value)
      }
  }

  fn main() {
      print(identity(42))
      print(identity<Text>("explicit"))
      print(collect([1, 2], |x| "{x}"))
      let holder = Holder { values: [1] }
      print(holder.replaceWith<Text>("done"))
  }
  ```

- **Current implementation status:** Implemented, tested and documented in the
  interpreter, structured bytecode VM, standalone VM, fused executables and
  WebAssembly. Inference uses non-closure arguments first, then closures,
  variadic arguments and spreads, then the expected return type. Explicit calls
  use `f<Int>(...)` and `obj.m<Text>(...)`. `crates/morrow-cli/tests/generics.rs`
  covers model parity, module functions, diagnostics and native refusal;
  `examples/generic-functions.morrow` is a runnable example. The direct native
  C backend refuses generic definitions and calls with `N001`.
- **Established design decisions:** Type parameters are substituted by the
  shared checker and evaluated by the shared polymorphic runtime; no separate
  monomorphisation is needed for the interpreter, VM, fused or WebAssembly
  paths. Conflicting bindings report `T030`, unresolved parameters report
  `T033`, explicit argument count errors report `T008`, explicit arguments on a
  non-generic call report `T011`, and generic function values report `T092`.
  Built-in `List`, `Map`, `Set`, `Queue`, `Stack`, `Deque`, `Option` and
  `Result` compose with generic functions and generic methods.
- **Unresolved questions:** Trait bounds and where-clauses; user generic types,
  generic classes and generic aliases (`T090`); const generics and region
  parameters; associated types; generic function values; monomorphising native
  code generation; explicit type arguments on every dotted lowercase module
  call spelling.
- **Dependencies:** Existing built-in generic types, checker substitution,
  bytecode type table, method lookup, runtime value/type helpers.
- **Planned phase:** Phase 2 (Type system and OOP), first implementation done;
  bounds and user generic types remain for the next type-system milestone.
- **Relevant tests and documentation:** `crates/morrow-cli/tests/generics.rs`,
  `examples/generic-functions.morrow`, `docs/types-and-classes.md`,
  `spec/01-syntax.md`, `spec/02-types.md`, `spec/04-errors.md`,
  `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Keep existing built-in type-argument syntax and
  comparison parsing (`a < b` remains comparison; adjacent lowercase `<...>`
  forms a call). `Ty::TypeParam` is appended to the bytecode type enum and the
  format minor is bumped from 3 to 4 (minor 3 added `Ty::Set`, minor 2 added
  spread expressions); minor 5 later appended `Ty::Regex`, `Ty::File`,
  `Iterator`, `ArgParser`, `ParsedArgs` and `ProcessOutput`; older minor images
  remain loadable.

### Variadic parameters and spread

- **Description and purpose:** Let a function accept zero or more arguments of
  one element type as a collection, and let a caller explicitly expand a
  collection into those arguments.
- **Proposed syntax and examples:**

  ```morrow
  fn sum(numbers: Number...) -> Number {
      var total: Number = 0
      for number in numbers {
          total += number
      }
      return total
  }

  let values = [1, 2, 3]
  print(sum())            // 0
  print(sum(1, 2, 3))     // 6
  print(sum(...values))   // 6
  ```

  The canonical spelling is `name: Type...` (trailing ellipsis). Legacy
  `...name: Type` remains accepted for grammar compatibility and carries the
  same meaning. A variadic parameter is always last and behaves inside the
  function as `List<Type>` (for example `Number[]`). `sum(1, 2, 3)` passes
  individual arguments. `sum(...values)` explicitly expands a `List<T>` or
  fixed array. `sum(values)` does **not** unpack; it is a type error with a hint
  to write `sum(...values)`.
- **Current implementation status:** Implemented, tested and documented in the
  interpreter, structured bytecode VM, standalone VM, fused executables and
  WebAssembly (`crates/morrow-cli/tests/variadics.rs`, `examples/variadics.morrow`,
  `docs/types-and-classes.md`, `spec/01-syntax.md`, `spec/grammar.ebnf`). The direct native C backend refuses variadic parameters and
  spread with `N001` instead of compiling different semantics. Imported C
  variadic functions remain unsupported by runtime FFI and report an explicit
  error. Closures do not accept variadic parameters. Using a variadic function
  as a first-class function value is rejected with `T092`.
- **Established design decisions:** No implicit array-to-variadic unpacking.
  Spread is allowed only as a call argument supplying the variadic parameter;
  it cannot fill fixed parameters. Spread accepts a `List<T>` or fixed array
  of the element type and flattens it in source order. Multiple spread and
  ordinary variadic arguments may be mixed after all fixed parameters. Named
  arguments cannot be used for the variadic parameter, and no fixed/named
  argument may follow a spread. The element type may be `Number`, so `Int` and
  `Float` elements convert under normal `Number` rules.
- **Unresolved questions:** Variadic function values and a type syntax for
  them; variadic closures; overload/generic interaction (no overload sets and
  generic functions and methods are implemented, while trait bounds and generic
  function values remain open); FFI variadic calls; native C lowering
  for a known element type; constructor/header-parameter variadics; nested
  spread of a list of lists (currently ordinary type checking decides; there is
  no special flattening of nested lists); named-argument calls to a fixed
  parameter combined with a spread are allowed only while fixed arguments come
  first.
- **Dependencies:** Call checking, collection types, `List` runtime values,
  parser argument list, AST/bytecode format, methods/constructors for call
  plumbing.
- **Planned phase:** Phase 1 (Milestone A), implemented now; native/FFI
  lowering later in Phase 2/6.
- **Relevant tests and documentation:**
  `crates/morrow-cli/tests/variadics.rs`, `examples/variadics.morrow` and
  expected output, `docs/types-and-classes.md`, `docs/text.md`,
  `spec/01-syntax.md`, `spec/grammar.ebnf`, `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Old prefix variadic syntax was previously parsed
  and rejected with `T092`; it is now accepted. `T092` is reused for invalid
  variadic declarations, variadic function values and generic function values;
  `T094` is spread misuse. The bytecode format minor version was bumped from 1
  to 2 (`FORMAT_MINOR = 2`) for the `ExprKind::Spread` AST node added at the end
  of the enum; the current format minor is 5 (minor 3 appended `Ty::Set`, minor
  4 appended `Ty::TypeParam`, `Ty::Queue`, `Ty::Stack`, `Ty::Deque` and
  `Ty::TextBuilder`, minor 5 appended the regex/file/iterator/CLI type tags);
  older minor images still decode.

### Built-in type aliases

- **Description and purpose:** Common friendly names for built-in types without
  creating nominal types.
- **Proposed syntax and examples:** `String`, `Integer`, `Boolean`, `Double`
  as type annotations; `Decimal` stays diagnosed (`T017`) rather than pretending
  Morrow has decimal arithmetic.
- **Current implementation status:** Implemented and documented in the checker,
  parser and LSP.
- **Established design decisions:** Built-ins are exactly `String = Text`,
  `Integer = Int`, `Boolean = Bool`, `Double = Float`. Users may declare
  `alias Decimal = Double`, but it means binary64.
- **Unresolved questions:** Whether more aliases such as `Byte` or `Long` are
  useful or misleading; do not add names that imply a different representation
  or width without a distinct spec decision.
- **Dependencies:** Transparent aliases.
- **Planned phase:** Phase 1, implemented.
- **Relevant tests and documentation:** `language_expansion.rs`, parser tests,
  LSP builtin docs, `docs/types-and-classes.md`, `spec/02-types.md`.
- **Compatibility concerns:** Keep these aliases permanent; never map `Double`
  to decimal or `Integer` to a different width.

## Phase 2 (Milestone D) — Type system and OOP

### Official `Number` type

- **Description and purpose:** First-class numeric type for code that accepts
  both integer and floating-point values without forcing everything into
  `Double` and without using `Dynamic`/`Json`.
- **Proposed syntax and examples:**

  ```morrow
  fn calculate(a: Number, b: Number): Number {
      return a + b
  }

  let x: Int = 10
  let y: Double = 2.5
  let result: Number = calculate(x, y)
  let count: Number = 10
  print(count / 2)          // 5: Int representation kept
  print(count as Double)    // 10.0
  ```

- **Current implementation status:** Implemented, tested and documented in
  interpreter, bytecode VM, fused executables and WebAssembly. Works in strict
  mode, collections, records/classes, `Option`, `Result`, JSON decode and
  aliases. Runtime keeps `Int` or `Float` representation. The direct native C
  backend rejects `Number` with `N001`. FFI conversion support is metadata only
  and not implemented for `Number` arguments/returns.
- **Established design decisions:** `spec/02-types.md` and
  `docs/types-and-classes.md`: `Int`, `Float` and `Double` convert to `Number`
  implicitly in every profile; narrowing needs `as Int`/`as Float`; two `Int`
  values keep integer arithmetic and division; mixed/`Number` operations
  promote to binary64 when a float value is involved; conversions above 2^53
  can lose precision; generic container element types remain invariant.
- **Unresolved questions:** Native lowering for `Number` (tagged value,
  specialization when concrete types are known, unboxed optimization); FFI ABI
  mapping; generic functions/classes with `Number` bounds; how `Number` behaves
  with future fixed-width numeric types; documentation of exact mixed
  comparison rules for all combinations.
- **Dependencies:** Interpreter/VM numeric operations, type checker conversions,
  native backend and FFI lowering; generics for generic use cases.
- **Planned phase:** Phase 2; interpreter/VM/fused/WASM work completed earlier,
  native and FFI lowering remain in Phase 2.
- **Relevant tests and documentation:**
  `crates/morrow-cli/tests/language_expansion.rs`,
  `examples/language-expansion.morrow`, `docs/types-and-classes.md`,
  `spec/02-types.md`, `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Do not redefine `Number` as a synonym for
  `Double` or `Dynamic`. Preserve representation and integer division. Native
  must refuse rather than miscompile until lowering is complete.

### Unified OOP and declaration syntax

- **Description and purpose:** Use one class/object model with value semantics
  for all declaration conveniences: custom constructors, automatic constructors,
  `init`, type-style data declarations and `extend`.
- **Proposed syntax and examples:**

  ```morrow
  class {
      value: Int
      constructor(start: Int) { self.value = start }
  }

  class Task(text: Text, done: Boolean = false)

  class Rectangle(width: Float, height: Float) {
      area: Float = 0.0
      init { self.area = self.width * self.height }
  }

  type Vec2 = { x: Number, y: Number }

  extend Vec2 {
      fn magnitude(): Number { self.x * self.x + self.y * self.y }
  }
  ```

- **Current implementation status:** Implemented and tested for `class`,
  `data class`, `type` records, header automatic constructors, explicit
  `constructor`, `init`, methods and `extend` methods. `extend` adds methods
  only and cannot add fields or alter layout. Interpreter, bytecode VM, fused,
  WebAssembly and LSP share the model. Direct native C refuses products with
  `N001`.
- **Established design decisions:** `docs/types-and-classes.md` and
  `spec/05-objects.md`: `class`, `data class` and `type` share one nominal
  product/value model; header parameters become public fields and automatic
  constructor parameters; field defaults run in declaration order; header
  parameters are assigned, then `init` runs once; custom `constructor` requires
  assigning every field without a default (`T034`); class literal rejected when
  a constructor exists; no implementation inheritance, `override`, `super` or
  `new`; implicit receiver is read-only `self: view Type`; mutation needs
  explicit `mut self`.
- **Unresolved questions:** Constructor delegation (`this(...)`); computed
  properties/getters; constructor overload rules beyond existing candidate
  matching; multiple `init`/ordering rules; whether anonymous `class { ... }`
  without a name is a local/anonymous product or needs syntax; extension
  coherence/visibility across packages; meaningful native lowering and memory
  layout guarantees.
- **Dependencies:** Checker product resolution, interpreter constructors,
  bytecode AST, native backend, LSP symbols; Phase 2 type system.
- **Planned phase:** Phase 2; core conveniences implemented. Remaining
  follow-ups in Phase 2.
- **Relevant tests and documentation:**
  `language_expansion.rs` (class styles and constructor errors), parser tests,
  `docs/types-and-classes.md`, `spec/01-syntax.md`, `spec/05-objects.md`.
- **Compatibility concerns:** Keep existing record literal and positional
  constructor calls working. Do not turn `extend` into layout-changing
  inheritance. Preserve value-copy semantics.

### Struct-like types through attributes

- **Description and purpose:** Represent value-oriented and C-compatible
  product types through attributes instead of a separate `struct` category,
  with enforceable guarantees.
- **Proposed syntax and examples:**

  ```morrow
  @struct
  type Vec2 = { x: Number, y: Number }

  @cstruct("Vector2")
  extern c type Vector2 = { x: Float, y: Float }

  @cstruct
  type PointF = { x: Float, y: Float }
  ```

- **Current implementation status:** Partially implemented. `@struct`,
  `@cstruct` and `extern c type` parse and are checked (`T016` field
  restrictions, `P0025` redundant/invalid attributes); they keep declaration
  order and value semantics in the interpreter/VM. No native layout, padding,
  ABI offsets or Morrow-side C header emission exists; direct native refuses
  products with `N001`. Runtime FFI uses C header layouts, not Morrow
  `@cstruct` definitions. Conversion hooks are unresolved.
- **Established design decisions:** `@struct` asserts field-order layout,
  value semantics and no hidden state; `@cstruct`/`extern c type` imply
  `@struct` with C-compatible fields only (`Int`, `Float`, `Bool`, `Char`,
  nested `@cstruct`); writing both `@struct` and `@cstruct` is `P0025`;
  attributes do not introduce implicit conversions.
- **Unresolved questions:** Whether `@cstruct` should emit C layout metadata
  and call C directly; copy/stack eligibility optimization guarantees; exact
  relationship to `extern c type` and `@layout(c)`; conversion hooks (`from`/
  `as`/`override` semantics); whether generic structs can be C-compatible;
  nested arrays/pointers and `Number` fields in C structs; how `@struct`
  compiles in native code.
- **Dependencies:** Native backend aggregate codegen, FFI manifest/layout,
  C header generation, type system conversion rules.
- **Planned phase:** Phase 2; layout/ABI completion in Phase 2 with FFI work
  (Phase 6 dependent).
- **Relevant tests and documentation:** `language_expansion.rs`
  (`struct_and_cstruct_attributes_state_layout_and_ffi_intent`), parser tests,
  `docs/types-and-classes.md`, `spec/01-syntax.md`, `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Do not turn `@struct` into a vague hint with no
  effect. Keep `type` usable without attributes. Do not silently change record
  semantics when an attribute is added; document what is enforceable today.

## Phase 3 (Milestone E) — Organization and configuration

### OOP organization modes (Project, File, Hybrid)

- **Description and purpose:** Let a project choose project-wide discovery
  (Kotlin/Java/Haxe style), explicit file imports (C++ style) or a hybrid
  default, with logical packages and flexible imports.
- **Proposed syntax and examples:**

  ```toml
  [language]
  oop_mode = "hybrid"   # "project", "file" or "hybrid"
  ```

  ```morrow
  package game.entities
  class Player {}

  import game.entities.Player
  import game.entities.*
  import game.entities as entities
  import entities.{player, enemy, npc}
  ```

- **Current implementation status:** Implemented and tested for `morrow check`,
  `run`, `test`, `lsp` and `morrow build`: project/file/hybrid modes, logical
  `package`, project-wide discovery where enabled, file imports, package
  imports, selected declarations, aliases, brace groups and direct-child file
  globs; `use` and `import` are synonyms. Circular package imports report `M-1`;
  visibility `T012`, ambiguity `T013`, file-mode package `T014`, missing imports
  `T006`. Multi-file builds were verified in all three OOP modes: bytecode and
  fused builds run full module semantics, and direct native builds resolve
  project types, constants and unqualified functions inside the native core
  and report `N001` outside it. `oop_packages.rs` checks bytecode, fused and
  native builds in `project`, `file` and `hybrid` modes, plus package alias
  builds in bytecode and fused modes.
- **Established design decisions:** `docs/modules.md` and `spec/12-modules.md`:
  file mode never enables project-wide discovery; package names are logical and
  need not match directories; file globs match direct child `.morrow` files
  only and exclude the importing file; namespace aliases do not expose bare
  names; cycles within a logical package are legal; cross-package cycles are
  `M-1`; resolution order is local, explicit import, project discovery, then
  alias/qualified path.
- **Unresolved questions:** Package-command parity for multi-file libraries;
  persistent build cache; cross-file import diagnostics and cycle limits;
  transitive dependencies; multi-package projects and incremental loading;
  whether file mode should allow explicit paths outside the project; LSP
  rename/references across packages; build performance on large projects; full
  native lowering for qualified module calls and methods outside the current
  native core.
- **Dependencies:** Package loader, resolver, checker module APIs, LSP project
  loader, CLI build commands, package metadata.
- **Planned phase:** Phase 3; core organization modes implemented, parity and
  tooling follow-ups remain.
- **Relevant tests and documentation:**
  `crates/morrow-cli/tests/oop_packages.rs` (10 end-to-end tests including
  multi-file builds in every OOP mode and package alias builds),
  `crates/morrow-cli/tests/fused_targets.rs` (multi-file target build),
  `crates/morrow-cli/tests/language_expansion.rs` (package/file mode aliases
  and classes), `cargo test -p morrow-lsp`, `docs/modules.md`,
  `spec/12-modules.md`, `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Preserve default `hybrid`. File globs must not
  trigger project-wide discovery. Do not require directory layout to match
  logical package names.

### General-purpose attributes and leniency

- **Description and purpose:** Formalize `@` attributes on functions, methods,
  classes, enums, type declarations, statements, files and scopes/blocks; use a
  scoped leniency model to separate type/conversion leniency from runtime fault
  tolerance.
- **Proposed syntax and examples:**

  ```morrow
  @file:leniency("slight")

  @leniency("strict")
  fn exact(value: Float) -> Float { value }

  @leniency("slight") {
      let ratio: Float = 5 / 2
  }
  ```

  ```toml
  [syntax]
  leniency = "slight"
  ```

  Profiles: `strict`, `slight`, `lenient`, `dynamic`, `fault-tolerant`.
- **Current implementation status:** Leniency profiles are implemented,
  tested and documented: project `[syntax]`/`[syntax.rules]`, file attributes,
  declarations/functions/structs/extends/methods, blocks, statements and
  constants; precedence and scope restoration; conversion recording; runtime
  `Json` conversion checks; `isolate` error boundaries (`Result<T, ErrorSet>`
  catching declared errors only, never panics); interpreter/VM/fused/WASM agree;
  native refuses non-strict with `N001`. Attribute parser is a closed namespace
  (`@struct`, `@cstruct`, `@test`, `@derive`/doc-like attributes, leniency
  family); user-defined attributes/macros are rejected by design.
- **Established design decisions:** D38, D39, `spec/27-leniency.md`,
  `docs/leniency.md`: strict is the default; leniency never disables bounds,
  overflow or memory-safety checks; `L-1`–`L-6` conversions; `@leniency` resets
  rule overrides; project < file < declaration < block < statement; `isolate`
  catches only declared error signals; unknown/invalid attributes error.
- **Unresolved questions:** How far the closed attribute set should grow for
  general-purpose metadata (deprecated, layout, inline, cfg, etc.); whether
  statement-level attributes beyond leniency make sense; class/enum attribute
  inheritance details; configurable implicit prelude settings; separation of
  compile-time conversion leniency from runtime panic policy; source-level
  `@file:` interactions with packages and editions; whether `override`/custom
  attribute hooks are ever allowed.
- **Dependencies:** Parser attribute representation, checker scoped config,
  interpreter runtime signal handling, native refusal policy, LSP hover/docs.
- **Planned phase:** Phase 3; leniency core implemented, broader attribute
  catalog and configuration remain.
- **Relevant tests and documentation:**
  `crates/morrow-cli/tests/leniency.rs`, semantics tests, `examples/leniency.morrow`,
  `docs/leniency.md`, `spec/27-leniency.md`, `spec/02-types.md` §2.10.
- **Compatibility concerns:** Existing code stays strict by default. Do not
  silently swallow errors or loosen memory/bounds/ownership checks. Keep
  attribute parsing deterministic and reject unknown names with useful lists.

### Official package namespace shorthand

- **Description and purpose:** Resolve short official names such as
  `import raylib` to the unique official namespace (`@morrow/raylib` or
  `@morrowlang/raylib`) while keeping unambiguous canonical identities.
- **Proposed syntax and examples:**

  ```morrow
  import raylib          // resolves centrally to @morrow/raylib or @morrowlang/raylib
  use @morrow/raylib     // explicit qualified name
  ```

- **Current implementation status:** Implemented, tested and documented in
  `morrow-package::identity`, package commands, manifests and lockfiles:
  unqualified names resolve to a unique official package, both namespaces are
  an ambiguity error, legacy unqualified packages are used only when neither
  official package exists, explicit qualified names never fall back, lockfiles
  use canonical identities, registry paths encode qualified names as one route
  segment. Compiler diagnostics/LSP completion for shorthand package imports
  depend on installed package metadata.
- **Established design decisions:** D40 and `IMPLEMENTATION_STATUS.md`:
  centralized identity resolution, no silent ambiguity, canonical ids in
  lockfiles/dependency metadata.
- **Unresolved questions:** Compiler/LSP resolution when both official
  namespaces exist but only one is installed; whether a project can pin a
  namespace preference; how deprecation/migration from legacy unqualified names
  works; registry discovery for shorthand diagnostics.
- **Dependencies:** `morrow-package` identity module, registry client, manifest
  and lockfile, compiler import resolver, LSP.
- **Planned phase:** Phase 3; package layer implemented, compiler/LSP edge
  coverage remains.
- **Relevant tests and documentation:**
  `crates/morrow-cli/tests/namespace_shorthand.rs`,
  `morrow-package` identity tests, `docs/packages.md`,
  `docs/registry.md`, `spec/26-ecosystem.md`.
- **Compatibility concerns:** Never rewrite an explicit qualified name. Never
  guess when both official namespaces exist. Keep existing legacy lockfile
  identities stable.

### Automatic standard library imports (layered prelude)

- **Description and purpose:** Make common foundational APIs available without
  imports while requiring explicit imports for specialized modules, and without
  automatically linking every library.
- **Proposed syntax and examples:**

  ```morrow
  print("Hello")             // prelude / std.io common API
  write("Text")
  let input = readLine()
  let values = [1, 2, 3]     // common collection type and methods
  let root = sqrt(9.0)       // basic std.math
  import std.net             // specialized module requires explicit import
  ```

- **Current implementation status:** Partially implemented. Predeclared
  functions cover `std.io` console helpers, `std.math` functions/constants,
  `panic`/`assert`, and fundamental types (`Int`, `Float`, `Number`, `Bool`,
  `Text`, `List`, `Map`, `Option`, `Result`, `Json`, capabilities). `Text` and
  `List`/`Map` methods are built in. `use std.*`/`import std.*` is accepted and
  ignored for supported predeclared names. Specialized modules are not
  implemented yet; there is no user-configurable prelude and no linker
  inclusion model because there is no separate std binary.
- **Established design decisions:** `spec/01-syntax.md` and D5:
  predeclared names are available everywhere; user declarations shadow free
  builtins; qualified `std.io.*`/`std.math.*` always name the builtin. No hidden
  auto-linking of GUI/network/database code.
- **Unresolved questions:** Exact prelude contents for `std.core` and `std.text`;
  how to configure/disable prelude parts per project; collision rules between
  prelude names and imports; whether prelude is edition-dependent (spec says no
  prelude changes between editions); how automatic common APIs are documented
  and resolved in the LSP; tree-shaking/link dependencies in a future compiled
  std; whether `import std.gui` is required always.
- **Dependencies:** Standard-library namespace implementation, checker name
  resolution, LSP builtin docs, build/linking model for future compiled std.
- **Planned phase:** Phase 4 (Milestone B) formalization; incremental with each
  std module.
- **Relevant tests and documentation:** Existing std io/math CLI tests,
  `docs/io.md`, `docs/math.md`, `docs/text.md` (new), `spec/01-syntax.md`,
  `spec/14-stdlib.md`, `IMPLEMENTATION_STATUS.md`.
- **Compatibility concerns:** Preserve existing `print`, `write`, `readLine`,
  `input`, `std.math` names and `use std.*` compatibility. Avoid introducing
  collisions that break old programs; user declarations keep shadowing
  builtins.

## Cross-phase dependency summary

```text
Aliases / concise types
   ├── Number collections and aliases
   ├── Variadic element types and spread collections
   └── Std collection APIs and prelude

Unified product model / @struct / @cstruct
   ├── Native layout + FFI
   └── Generic classes / traits / reflection

OOP organization modes
   ├── Compiler/LSP package completion
   └── Package shorthand + tooling

Capabilities and runtime
   ├── std.fs / std.sys / std.net / std.time
   ├── std.concurrent
   └── std.gui / std.media

Reflection + FFI + generics
   ├── std.reflect
   ├── std.db / std.media
   └── advanced framework support
```

## Roadmap maintenance

When a feature changes state:

1. Update its entry here with the new status and evidence.
2. Update [progress.md](progress.md).
3. Update [IMPLEMENTATION_STATUS.md](../../IMPLEMENTATION_STATUS.md) for the
   shipped implementation, plus tests, examples and user docs.
4. Keep unresolved questions visible. If a decision is made, add it to
   [DECISIONS.md](../../DECISIONS.md) and the relevant `spec/` chapter.

Status vocabulary: `Planned`, `Design required`, `In progress`, `Implemented`,
`Tested`, `Documented`, `Blocked`. A feature can need work in several status
dimensions; the tracker records the weakest missing piece rather than hiding it.

## Implemented: generic types and traits (24 December 2026)

User generic classes, generic aliases, generic functions/methods with bounds
and inference, and parsed `trait`/`extend` implementations with default methods
are implemented across interpreter, bytecode VM and fused VM. The checker
predeclares `Equatable`, `Comparable`, `ToText`, `Hash`, `Clone`, `Default`,
`Iterable<T>`, `Iterator<T>`, `Serializable`, `Reader` and `Writer`. Native
supports trait declarations, static dispatch, materialized default methods and
primitive protocol methods; generic user types/functions still report `N001`.
Bytecode format minor is 6.
