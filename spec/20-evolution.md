# 20 — Evolution, compatibility and governance

Status: **normative** for editions, semver and ABI policy; the governance model is
a proposal. The v0.2 reference interpreter is a single-file toolchain: it has no
edition switch, package resolver or stable ABI yet. The policies here are the
contract the implementation is being built against.

## 20.1 The problem

A language that cannot change dies; a language that changes freely fragments.
The usual failure modes:

- **Accumulated legacy.** Every bad decision is kept because someone, somewhere,
  depends on it. After twenty years the language is a museum with a compiler.
- **Perpetual breakage.** Each release breaks code, so users pin old compilers
  and the ecosystem splits into generations.
- **Silent semantic change.** A compiler upgrade changes behaviour without a
  version bump, and reproducibility dies.

Morrow's mechanism is **editions**: opt-in bundles of defaults and lint levels,
with one compiler that understands every supported edition.

## 20.2 Editions

```toml
[package]
edition = "2026"
```

- An edition is released every **three years** (2026, 2029, 2032, …).
- An edition may change: default lint levels, name resolution corner cases,
  desugaring of sugar, default profile settings, and the availability of
  deprecated items. It **may not** change the meaning of syntax that compiled
  before, except where the old meaning was a known bug that a lint has warned
  about for at least one edition.
- The compiler supports the current edition and the **two previous** ones. A
  project on 2026 compiles with the 2032 compiler.
- `morrow fix --edition 2029` applies the mechanical migrations. It is the same
  engine as `morrow fix`, with a curated migration set per edition.
- **E-1.** Editions never change the ABI contract of `@layout(c)` types or of
  `morrow-abi`. Those are versioned separately.

**E-2.** Edition changes are driven by a *migration lint* first: the new
behaviour is available behind a lint in the previous edition, so authors can opt
in early and test. An edition with no migration lints is not ready.

What an edition is allowed to do, with examples:

| Change | Allowed in an edition? | Why |
|---|---|---|
| Change the default of `--check` | yes | a build default, not semantics |
| Make a previously-warning lint deny | yes | with a migration lint in the prior edition |
| Change how `for` desugars (same observable behaviour) | yes | implementation detail |
| Rename a keyword | **no** | breaks parsing; needs a new keyword or nothing |
| Make `Int` 32-bit on some target | **no** | semantic, silent breakage |
| Remove a deprecated stdlib function | **no** (removal is a major-version stdlib event) | editions do not remove APIs |

## 20.3 Semver for a language with effects

The public API of a package is not just its types. The interface file
([09 §9.7](09-compiler.md#97-incremental-and-parallel-compilation)) records types,
effects, capability parameters, region parameters, inferred return types and
error sets. A change is classified by its effect on *callers that compile today*.

| Change | Classification | Reason |
|---|---|---|
| Add a private item | patch | invisible |
| Add a public item | minor | additive |
| Add a parameter with a default | minor | existing calls still compile |
| Add a field with a default to a `@sealed` type | minor | construction sites still work |
| Add a variant to a `@sealed` enum | minor | exhaustive matches in *other* packages break, so sealed enums cannot be matched exhaustively outside the package |
| Add a variant to an open enum | **major** | downstream `match` becomes non-exhaustive |
| Add an effect (`alloc` → `{alloc, block}`) | **major** | a caller in `realtime`/`embedded` may stop compiling |
| Remove an effect | minor | strictly more permissive |
| Add a capability parameter | **major** | every caller must now supply it |
| Remove a capability parameter | **major** | every call site must drop an argument |
| Widen a parameter type (`view Text` → `view dyn Error`) | minor | callers still type-check |
| Narrow a return type | **major** | callers relying on the wider type break |
| Add `throws E` | **major** | callers must handle or propagate |
| Remove `throws E` | minor | callers' `?` still compiles (dead branch) |
| Change a contract (`requires`/`ensures`) | **major** | behaviour is part of the promise |
| Change observable behaviour | **major** | |
| Change documentation only | patch | |

**E-3.** `morrow semver-check old.morrowi new.morrowi` produces this
classification mechanically and is a required CI step before publishing. "Did I
break anyone?" is a command.

**E-4.** Inferred return types and inferred error sets of public functions are
part of the interface. A change in the body that changes an inferred type is a
version change, and the compiler reports it. Authors who do not want that
coupling write the type explicitly — which is why the lint
`missing-return-type-on-public` exists.

## 20.4 Deprecation

```morrow
@deprecated(since: "1.4", use: "readTextUtf8", reason: "panics on invalid UTF-8")
pub fn readText(path: view Text) -> Text { ... }
```

- A deprecated item MUST have `since` and either `use` or `reason`.
- Using it produces a warning in the declaring package's next minor version and
  a deny-by-default warning one minor version later, controlled by the
  `deprecated` lint group.
- Removal requires a major version bump of the package. There is no "removed in
  a minor" path, and no indefinite deprecation: an item deprecated for two major
  versions and unused in the registry's compatibility run may be removed by a
  stdlib major release.
- `morrow fix` rewrites calls to the replacement where the mapping is mechanical.

## 20.5 ABI policy

**E-5.** The Morrow language ABI (struct passing, name mangling, vtable layout,
generic instantiation) is **private to the compiler**. It may change in any
release. This is deliberate: freezing an ABI in year one freezes bad decisions
for decades, and the performance and safety work needs the freedom.

Two stable ABIs exist, and only two:

1. **`@layout(c)` types and `extern c` functions.** The C ABI is the interop
   contract, and it is stable by definition ([11](11-ffi.md)).
2. **`morrow-abi` for plugins.** Versioned per major version, frozen within a
   version, with a compatibility table. A plugin built for `morrow-abi 1` loads
   in every host that supports version 1.

**E-6.** The runtime and the compiler share a version. Mixing them is a hard
error at link time, not a warning ([10 §10.9](10-runtime.md#109-determinism-and-reproducibility-of-the-runtime)).
`morrow doctor` diagnoses it.

Consequences, stated honestly:

- You cannot hot-swap a `.morrow` shared library built by a different compiler
  version. Use `morrow-abi` for that.
- You cannot publish a binary library for Morrow code. Publish source; the
  registry builds it reproducibly.
- `dyn Trait` vtables are not ABI-stable, so a `dyn` value cannot cross a plugin
  boundary. The ABI has its own dispatch table.

## 20.6 Stability tiers

| Surface | Guarantee |
|---|---|
| Language syntax and semantics | stable within an edition; changes via editions |
| `core`, `alloc` | frozen at 1.0; can never break |
| `std` | deprecation with two editions of notice; removal only in a stdlib major |
| Official packages | semver, independently versioned |
| `morrow-abi` | frozen per major version, support window of 5 years |
| Compiler CLI flags | stable except those marked `--unstable-*` |
| JSON diagnostic schema | versioned, additive changes only |
| `.morrowi` interface format | versioned with the compiler; not stable across compilers |
| Registry API | versioned, with a 12-month deprecation window |

## 20.7 Feature lifecycle

```text
idea → RFC → accepted → experimental (morrow-nightly, @experimental gate)
     → stabilized (edition N) → deprecated → removed (edition N+2)
```

- **No unstable features in stable compilers.** A stable compiler has no feature
  gates that change behaviour. This is a hard rule: `cargo`-style feature flags
  in the compiler are how languages end up with a permanent second dialect.
- An `@experimental` attribute is a compile error unless the crate declares
  `experimental = true` and builds with `morrow-nightly`.
- Stabilisation requires: a reference section in the spec, a conformance test
  suite, two independent implementations agreeing, a migration story, and a
  published cost analysis.
- Removal requires a replacement, a migration lint active for two editions, and
  zero registry usage in the compatibility run (or an approved exception).

## 20.8 Testing compatibility at scale

Borrowing the only technique that has ever worked:

- **Registry cratering.** Every compiler release builds and tests every package
  in the registry, plus a curated set of large applications. A regression is a
  release blocker.
- **Differential semantics.** Every test runs on the interpreter and on each
  backend; results must match bit for bit under strict float mode
  ([09 C-8](09-compiler.md#96-monomorphisation-and-codegen)).
- **Spec conformance suite.** A language-independent test suite (`.morrow` files
  with expected diagnostics and outputs) that any implementation can run. It is
  the definition of "this is Morrow".
- **Semver corpus.** A corpus of interface-file pairs labelled with their true
  classification, used to test `morrow semver-check`.

## 20.9 Governance

A proposal, because the specification cannot dictate institutions:

- **Core team** of five: language, compiler, runtime, library, community. Two-
  year terms, staggered, with a public conflict-of-interest register.
- **RFC process.** Any change to the specification needs an RFC with: motivation,
  design, alternatives, drawbacks, impact on the three proof levels, migration,
  and cost. Review period of four weeks, final comment period of ten days.
- **FCP requires consensus** of the core team, not unanimity. Dissents are
  published with the decision.
- **Specification is normative.** The compiler is an implementation. A second
  independent implementation is an acceptance criterion for 1.0 and a
  requirement for any "stable" claim afterwards.
- **No single-vendor control.** The registry, the trademark and the conformance
  suite are held by a foundation before 1.0. Until then, this document is the
  only authority, and it says so.

## 20.10 Keeping the identity

The risk after a decade is not syntax drift; it is **conceptual drift**: features
that each make sense alone and together make a language nobody can hold in their
head.

Three defences:

1. **The three-level test.** Every proposal must state what it does at the
   inferred, checked and ruled levels. A feature that only exists at one level is
   suspect.
2. **The one-word test.** Every new concept must be named, and the name must
   enter the terminology table ([19 §19.4](19-learning.md#194-terminology-discipline)).
   A concept that needs two names is two concepts.
3. **The removal budget.** Every edition must remove or simplify at least one
   thing. A language that only adds is a language that is dying slowly, and
   making removal a scheduled obligation is the only known cure.

## 20.11 What we would do if the thesis fails

If the prototype shows that the three levels cannot coexist (annotation rates,
compile times, or error quality miss the gates in
[00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)), the fallback is explicit and ordered:

1. **Drop the inferred level for memory** and make `&T`/`mut T` mandatory at
   public boundaries (closer to Rust, keeping the unified error and capability
   models).
2. **Keep the profiles** but narrow them to `core`/`system`/`app`.
3. **Keep typed failure propagation (`throws` with error sets), explicit
   `Result`, capabilities and the effect set** — these are the parts with the
   least risk and the most distinct value.

That order is written down so that a future team under pressure does not
improvise. A design that does not say how it would retreat cannot be trusted to
advance.
