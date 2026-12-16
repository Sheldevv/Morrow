# 00 — Vision and principles

## 0.1 The problem, stated honestly

Programming languages fail general-purpose work in four predictable places.

**The memory cliff.** A language that manages memory for you (Java, C#, Go,
Python, JavaScript) gives a beginner a working program in five minutes. Then the
project needs a memory-mapped file, a fixed-layout struct for a device, or a
60-frame-per-second budget with no pauses. The language cannot express it
without `unsafe`, `Span`, `stackalloc`, JNI, or a rewrite. The reverse is worse:
Rust and C++ give you everything and make the first data structure an exercise
in aliasing rules.

**The concurrency cliff.** In most languages, you write ordinary code, and then
one day you need to wait on two things at once. Now you learn a second language
inside the language: `async`, `await`, executors, `Send`/`Sync`, pinning,
cancellation tokens, or worse, a completely different programming model such as
an actor framework. Functions acquire colours. Libraries must be written twice.

**The effect blindness.** A signature like

```morrow
fn loadProfile(id: UserId) -> Profile
```

tells you nothing. Does it touch the disk? Open a socket? Allocate 400 MB?
Block for a second? Throw? Mutate a global? Return `None`? You find out by
reading the body, by profiling, or in production.

**The authority problem.** A library that parses a colour code from a config
file can also read your SSH keys, because it runs with your authority and
nothing in the type system says otherwise. Permission manifests bolt a partial
fix on top (Android, browsers) but the language remains ambient-authority.

These are not four separate problems. They are one problem:

> **The features that make a language safe and the features that make it fast
> are attached to different proof obligations, and languages expose the proof
> obligation as a feature boundary.**

## 0.2 The thesis

> **A programming language should have one semantics and three levels of proof.**

The *semantics* — what a program means, what the syntax means, what the type
rules are, how values behave — never change. The *proof level* changes what the
compiler must establish, and what the runtime is allowed to do.

| Level | Programmer writes | Compiler does | Runtime may do |
|---|---|---|---|
| **Inferred** | Nothing | Proves what it can; inserts a documented check or fallback otherwise | Allocate, collect, suspend, unwind, check |
| **Checked** | A local annotation (`view T`, `mut T`, `region r`, `requires`, `pure`) | Verifies the annotation; rejects the program when it does not hold | Only what the annotation permits |
| **Ruled** | Nothing; the *profile* chooses | Rejects whole classes of behaviour, and reports which call broke the rule | Nothing beyond the profile's contract |

The critical property: **a program at level 3 is still written in the same
language as a program at level 1.** Not a dialect, not a subset with different
keywords, not a separate "unsafe" language. The systems programmer writes
`let`, `fn`, `match` and `for` exactly as the beginner does; they simply add
annotations the beginner never needs, and build with a profile that forbids the
runtime the beginner relies on.

This is what "progressive control" must mean if it is to mean anything. A
language whose beginner subset and expert subset differ in *syntax* has not
scaled; it has two languages sharing a parser.

## 0.3 Why the three levels are not just "easy mode" and "hard mode"

Easy and hard modes are a lie, because code moves between them. A prototype
becomes a product. A script becomes a service. The purpose of the three levels
is that **the same text can be re-checked at a stronger level without a
rewrite.**

Consider this function:

```morrow
fn total(prices: &List<Money>) -> Money {
    var sum = Money.zero
    for p in prices { sum += p }
    return sum
}
```

- **Level 1:** `prices` is a read view; the borrow checker proves the caller's
  list is not mutated during the call. No annotation was needed beyond `&`,
  which the IDE inserts on request.
- **Level 2:** add `pure` and the compiler proves the function allocates
  nothing, blocks on nothing, and cannot fail. That is a promise a hot loop can
  rely on, and the compiler enforces it at every call site in the program.
- **Level 3:** build with `profile realtime`, which forbids `alloc`, `block`,
  `panic` and `suspend`. `total` compiles unchanged. A function that allocated
  a temporary list would fail to compile, and the diagnostic names the call.

The same function, the same body, three different guarantees. No rewrites, no
`unsafe`, no second language.

## 0.4 The design principles, with teeth

Most language manifestos list virtues. These are written as rules with
consequences, because a principle that cannot lose an argument is decoration.

### P1. Costs are visible or provably absent

- Operators on numbers never allocate, never call user code, never fail.
- `a.b` never runs a function. There are no property getters. If you want a
  computed value, write `a.b()` and pay for a call honestly.
- A function call in a `pure` context provably allocates nothing.
- `for x in list` borrows; it does not copy.
- Copying a `List` is O(1) (copy-on-write) but the first write after a shared
  copy is O(n). The tooling can point at the write (`morrow explain --cost`).
- No implicit conversions between numeric types. `Int + Float` is an error with
  a fix-it, not a coercion, because the coercion is the bug and the error is the
  teaching moment.

### P2. One way to express one idea

There is no `println!` and `println`. No `async fn` and `fn ... -> impl Future`.
No `struct` and `record` and `class` and `data class`. One syntax per concept,
one concept per syntax. When the standard library needs a weaker primitive
(`Builder` next to `Text`), the two have clearly different types and names.

### P3. Local reasoning

A function's signature plus its effects plus its capability parameters tell you
everything relevant about its behaviour. There is no ambient allocator, no
ambient clock, no ambient environment, no hidden global mutable state, no
implicit thread-local context. Anything a function can observe, it was given.

### P4. Safety has a boundary, and the boundary is written down

Safe code is memory-safe and data-race-free. `unsafe` is a block kind and a
capability; it is enumerated by `morrow audit --unsafe`; each unsafe operation
requires a documented safety argument; FFI is unsafe by default. The
specification states exactly where guarantees stop (see
[03 §3.9](03-memory.md#39-guarantees-and-where-they-stop)).

### P5. Determinism is a feature you can ask for

A build can require that the program has no data races, no unseeded randomness,
no wall-clock reads, no unordered iteration, and a scheduler with a seed. Then
the same program, run twice, produces the same output and the same interleaving.
This is not the default (it costs performance), but it is one flag away and it is
enforced by the type system, not by discipline.

### P6. The compiler is a collaborator

Diagnostics must explain *why*, show the *proof chain*, and offer a *fix*. A
type error that says "mismatched types" is a bug in the compiler's
communication, not in the user's program. See [15 §15.4](15-tooling.md#154-what-a-good-error-looks-like)
for worked examples with the actual rendering.

### P7. Compatibility is a feature, not an afterthought

Editions every three years; a compiler that supports the previous two; effect
changes counted as semver-relevant; a normative specification with a second
implementation as an acceptance criterion; a registry that forbids re-publishing
a version. See [20](20-evolution.md).

### P8. The runtime is a menu, not a monolith

Unused runtime components are not linked. A program with no tasks links no
scheduler. A program with no GC in its profile links no collector. The
`hello world` binary in `profile embedded` contains a `_start`, a write, and
nothing else — and we verify this by asserting symbol absence in CI, not by
hoping the linker is clever.

### P9. Interoperability is a first-class feature of the *type system*

Foreign values are typed, ownership at the boundary is explicit
(`Foreign<T>` handles), and every FFI declaration states its safety contract.
Binding generation is part of the toolchain (`morrow bindgen`), not a separate
ecosystem of half-maintained crates.

### P10. When in doubt, choose the rule that makes the error message better

This is a tiebreaker, not a slogan. It is why implicit numeric conversion is
off by default (leniency is an opt-in lexical policy with explicit conversions; see [02 §2.10](02-types.md#210-leniency-profiles-and-conversions)), why a bare trait name in type position is an error rather than
dynamic dispatch, and why `mut T` replaced `&mut T`: the error text becomes
"cannot borrow `prices` as write because it is also borrowed as read here",
which names the two *ideas*, instead of a puzzle about ampersands.

## 0.5 The cost model

Performance is a design property. Morrow gives three kinds of cost statement,
and nothing in between:

1. **Free.** Provably no code, no allocation, no branch: field access, numeric
   operators on machine types, generic instantiation, `const` evaluation,
   zero-cost newtypes, `&T`/`mut T` parameter passing.
2. **Bounded and visible.** A known, small cost at a specific syntactic
   position: a copy-on-write check at a container mutation, a bounds check on an
   index, a virtual dispatch through `dyn`, a reference-count increment on clone,
   a task spawn.
3. **Explicitly requested.** Costs you asked for by name: `Box.new`,
   `Shared.new`, `task { }`, `Arena.new`, `json.encode`, `sort`.

There is no fourth category. A construct whose cost depends on a whole-program
analysis in a way the programmer cannot see is a design defect. Where whole-
program analysis *removes* cost (escape analysis, devirtualisation,
monomorphisation), that is a bonus described in [16](16-performance.md), not a
guarantee the language sells.

## 0.6 The portability ladder

Because the language is the same everywhere, portability is a gradient rather
than a set of ports. Write for the strictest profile you might need, and your
code runs everywhere.

```text
core        no runtime, no allocator, no threads, no unwinding    (kernel, bootloader)
embedded    static allocator, no threads, panic = abort           (microcontroller)
system      allocator, threads, arenas, optional unwinding        (CLI, server, game engine)
app         + garbage collector + M:N scheduler                   (desktop, web service, mobile)
script      + JIT, `Any`, faster builds                           (automation, REPL)
wasm        browser/edge, single-threaded default                 (web front end, edge function)
```

Going *down* the ladder narrows what the runtime may do, so some programs stop
compiling: they used something the lower profile forbids. Going *up* never
breaks a program. The compiler tells you the exact call that blocks the move,
and the diagnostic offers the three real options (remove the effect, add a
capability, or stay on the higher profile). This rule is the core of
[07 §7.6](07-effects.md#76-profiles).

## 0.7 Non-goals

Morrow deliberately does **not** attempt:

- **A universal binary ABI.** The language ABI is private to the compiler;
  stable ABI exists only for `@layout(c)` types and the plugin ABI
  ([20 §20.5](20-evolution.md#205-abi-policy)). Pretending otherwise freezes bad decisions
  for decades.
- **Transparent interop with managed runtimes.** Calling JVM, .NET or Python
  code goes through an embedding API and generated bindings, not through a
  fiction of a shared object model. `int` is not `java.lang.Integer`.
- **A single true paradigm.** Records, sums, traits, closures, and imperative
  code all exist because all of them earn their place. Inheritance-by-default,
  macros-by-token, and universal null do not.
- **Formal verification of arbitrary programs.** Contracts and refinements are
  checked where they are cheap and tested where they are not. Full functional
  correctness is out of scope, and no syntax pretends otherwise.
- **Replacing C at the ABI level on day one.** The first release targets the C
  ABI and a curated set of foreign languages. Everything else is a roadmap item
  with an honest date range.

## 0.8 Vocabulary

Precision here saves thousands of words later.

| Term | Meaning |
|---|---|
| **Value** | A typed piece of data. Values are owned, unless they are views or handles. |
| **Place** | A storage location: a local, a field, an element, the target of a view. |
| **View** | A non-owning reference to a place: `view T` (read) or `mut T` (write). Bounded by a region. |
| **Region** | A set of allocations with one lifetime and one policy: stack frame, named arena, runtime heap, `static`, or foreign. Also the *name* used to relate view lifetimes. |
| **Policy** | What a region does at runtime: free at scope exit, reference-count, garbage-collect, never free (foreign). |
| **Ownership** | The rule that each value has exactly one owner, which decides when the value dies. Copyable values opt out by copying. |
| **Effect** | A fact about how code runs: allocates (`alloc`), may pause (`suspend`), may block a thread (`block`), may abort (`panic`), may break the type system's assumptions (`unsafe`). Inferred; part of the type. |
| **Capability** | An unforgeable value that grants authority: `Fs`, `Net`, `Clock`, `Rng`, `Dyn`, `Gpu`, `Assets`. Part of the signature; enforced at run time. |
| **Profile** | A build-wide contract on the runtime and allowed effects. |
| **Proof level** | Inferred, checked, or ruled — how much the compiler must establish. |
| **Edition** | A periodic, opt-in set of defaults and lint levels. Editions do not fork the language. |
| **Pure** | No allocation, no suspension, no blocking, no panic, no unsafe, no capability use. The strongest useful effect bound. |

## 0.9 What would make this design wrong

A design document that cannot be falsified is marketing. These observations
would show the thesis is wrong:

1. **If ordinary code needs region annotations in more than ~5% of functions**,
   then inference failed and Morrow is Rust with extra steps. The prototype must
   measure this rate on realistic code.
2. **If the capability parameter is threaded through more than ~15% of
   functions**, then authority-as-a-value is too viral and must be replaced by a
   scoped-handler mechanism. The examples in [17](17-examples.md) are the
   evidence we have so far; they thread it through about one function in eight.
3. **If the specialisation of generics produces binaries 3× larger than
   hand-written C for a 50k-line program**, monomorphisation must become
   optional-by-default with `dyn`-based fallback.
4. **If the borrow checker rejects more than one in twenty realistic
   application-level functions**, the checked level is mispriced and needs a
   checked-fallback mechanism (see the unresolved item in
   [22 §22.6](22-limitations.md#226-unresolved-decisions)).
5. **If `morrow run` on a 100k-line project exceeds one second of incremental
   rebuild**, the query architecture must change before the syntax is frozen.

Each of these is a measurable acceptance criterion for the prototype phase in
[23](23-roadmap.md), not a matter of taste.
