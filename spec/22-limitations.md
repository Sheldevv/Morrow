# 22 — Known limitations and unresolved decisions

Status: **normative** as a statement of limits. A specification that does not
list what it cannot do is advertising, not engineering.

**Implementation boundary.** This chapter describes limits of the target
language. The v0.3 reference toolchain implements a subset; see
[IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md). It has a native C11
backend for a scalar core, a structured bytecode VM and fused executables, but
no copy-on-write, regions, GC, tasks, traits, monomorphised generics, modules,
FFI, full borrow checker or fixed-width bytecode. None of the limits below is a
claim that the feature exists today.

## 22.1 The summary

Morrow is not a perfect language, and this chapter is why. The five structural
limitations are:

1. No user-defined algebraic effects, so some control-flow abstractions need
   libraries or state machines.
2. Object-oriented designs that rely on implementation inheritance need
   forwarding.
3. No higher-kinded types, so container abstraction uses associated types.
4. Refinements are checked cheaply, not proved in general.
5. Hard real-time behaviour is a profile-level goal, not a demonstrated property.

Everything else in this chapter is smaller, or unresolved rather than limited.

## 22.2 No algebraic effects and handlers

**What is missing.** A user-defined effect with operations and a handler that can
resume the computation: generators, user-level coroutines, mockable I/O,
transactions that abort and retry, dependency injection via an implicit context.

**Why it is missing.** Handlers that resume need continuations; in a systems
language that means CPS (code size, opaque stacks) or stack copying (per-perform
cost). Effect rows also make inference and error messages substantially worse,
and a handler installed by a caller changes the meaning of a callee's
`perform` at a distance, which breaks the local-reasoning principle (P3).

**What to use instead.**

| Need | Mechanism |
|---|---|
| Logging, metrics, tracing | a `Logger` capability parameter |
| Database transactions | a `Tx` value with `defer rollback` |
| Dependency injection, mocking | a trait object passed as a parameter |
| Cancellation | structured scopes and `Cancelled` |
| Generators | an explicit state machine, or `Iterator` with a cursor |
| Retry/backoff | a library combinator over a closure |

**Cost.** Some elegant designs become explicit state machines. A coroutine-based
parser is ~30% more code. This is the price of the guarantee, and it is accepted.

## 22.3 Object-oriented ergonomics

**What is missing.** Implementation inheritance, implicit `this`, properties, and
ambient object identity.

**Consequence.** A wrapper that forwards twelve methods writes twelve methods.
A parent-pointer tree needs `Shared`/`Rc` or indices. A GUI framework modelled on
classic widget hierarchies does not translate one-to-one.

**Mitigation.** Composition with explicit forwarding is clearer, but it is more
code. A possible addition is a `delegate` clause in `extend` blocks:

```morrow
extend Padded : Widget {
    delegate measure, draw to inner
    delegate onEvent to inner
}
```

It is **not** in v1 because it adds a second way to define methods and a new
resolution rule for name collisions, and because the first GUI package should
prove the need. If it does, this is the syntax we would add — not inheritance.

**Also missing:** properties. `p.x` is always a field. A computed value is
`p.x()`. This is deliberate (P1: field access is free), but it makes binding-heavy
UI code use explicit calls.

## 22.4 No higher-kinded types

**What is missing.** `trait Functor<F<_>>`, `Monad`, generic abstraction over
`Result`/`Option`/`List` at once, and many category-theory-shaped libraries.

**Workaround.** Associated types (`Iterator::Item`), concrete types, and
combinators written per container. The standard library has `map` on each
collection rather than one `Functor` method.

**Why.** HKT makes inference harder, error messages longer, and compile times
worse, for a feature most application code never touches. The design refuses to
pay a global cost for a library-authoring convenience.

**What it blocks.** Generic code that is polymorphic over *any* container. An
author who needs it must use `dyn Iterator` or write the abstraction per
container. This is a real gap for functional-programming libraries.

## 22.5 Hard real-time guarantees

**What is promised.** `profile realtime` forbids `alloc`, `suspend`, `block`,
`panic` and `unsafe`, so the *code* has no unbounded operations. That is a
compile-time property and it is checkable.

**What is not promised.**

- Worst-case execution time. No WCET analysis exists, and the optimiser is not
  WCET-aware.
- Interrupt latency. That is the platform's property, not the language's.
- Cache and memory-bus behaviour. Non-moving data helps, but cache analysis is
  not performed.
- Scheduler guarantees. `realtime` has no scheduler; tasks are static, and the
  platform's scheduler decides.
- Bounded stack usage. Recursion is still possible in `realtime`; a lint warns,
  but there is no static bound.

**Honest statement:** `realtime` gives you *no unbounded primitives in the
source*, which is necessary but not sufficient for hard real-time. A certified
system would need WCET tooling and a qualified compiler, neither of which exists
in v1 ([23](23-roadmap.md) schedules an analysis plugin as research).

## 22.6 Unresolved decisions

Fourteen items are deliberately not settled. Each lists the options and the
current lean.

| # | Question | Options | Lean |
|---|---|---|---|
| U1 | Full effect polymorphism? | (a) purity-only bounds, v1; (b) effect rows with inference; (c) effect variables only in explicit signatures | (a) for v1; (c) as a compatible extension if real code demands it |
| U2 | Region inference quality | (a) anonymous call-scoped regions; (b) inferred escape regions; (c) mandatory labels | (a); measure annotation rate, fall back to (b) |
| U3 | Runtime-checked `Cell<T>` borrow errors | (a) panic with a message; (b) return `Result` from every access; (c) per-thread "borrow failure" handler | (a), with a debug-only backtrace of the conflicting borrows |
| U4 | Type invariants (`invariant` clause) | (a) checked after every `mut` call; (b) checked at construction only; (c) drop the feature | (b) if (a) is too expensive; the feature is experimental either way |
| U5 | SMT-backed refinement checking | (a) none (v1); (b) an optional plugin; (c) built-in solver with a budget | (b): keep the core compiler small and deterministic |
| U6 | GPU subset and memory model | (a) restricted kernel language; (b) full language with a device effect; (c) library-only via intrinsics | (a), with a documented subset |
| U7 | Stackless suspension for Wasm | (a) require explicit `suspend` bounds; (b) asyncify/stackful emulation; (c) no tasks on Wasm v1 | (c) for v1, then (a) |
| U8 | Self-hosting timeline | (a) compiler in Rust forever; (b) self-host at 1.0; (c) self-host a component at a time | (c) — the front end first |
| U9 | Plugin ABI scope | (a) scalars, text, bytes, handles; (b) also structs and callbacks; (c) full Morrow ABI | (a) frozen for v1, (b) additive later |
| U10 | GC pause target | (a) 1 ms p99; (b) 5 ms; (c) no target, document behaviour | (a) as a goal, measured on the reference machine |
| U11 | Determinism overhead | (a) single-threaded seed mode; (b) deterministic parallelism with ordered reductions | (a) in v1, (b) research |
| U12 | Units of measurement syntax | (a) library `Quantity` + operators; (b) literal suffixes (`9.81 m/s^2`) | (a); (b) needs parser work and buys nothing semantic |
| U13 | Trait method contracts | (a) conformance inherits preconditions; (b) conformance may weaken preconditions and strengthen postconditions; (c) no contracts on traits | (b) is the principled answer; (a) is safer to implement, so v1 does (a) and documents it |
| U14 | `comptime` collections | (a) allow, embedded in read-only data; (b) values only, no collections | (a) with a byte budget, because lookup tables are the main use |

**Why list them instead of deciding?** Because pretending they are settled would
make the rest of the specification dishonest. Each has a concrete lean, an
implementation cost, and a test that would settle it. They are tracked as RFCs
before 1.0.

## 22.7 Self-reference and graph mutation

**The limitation.** A value cannot contain a view into itself (M-13), so a
self-referential struct (`struct Node { next: &'a Node }` in Rust terms) is not
expressible with views. Graph mutation through views is similarly restricted:
you cannot hold a `mut` view into a node while mutating the list that owns it.

**Workarounds, in order of preference:**

1. **Indices.** Store `usize`/`NodeId` and resolve through an arena or a `List`.
   This is what data-oriented code does, and it is faster (no pointer chasing,
   better locality).
2. **`Rc<T>` + `Cell<T>`.** Deterministic destruction, checked borrows at run
   time. Cycles leak; break them explicitly or use `Weak`.
3. **`Shared<T>`.** GC, cycles, no destructors.
4. **`unsafe`.** If none of the above fits, a raw pointer with a documented
   invariant. The audit lists it.

**Why not allow self-reference?** It requires either a moving GC (which breaks
views, [10 §10.3](10-runtime.md#103-the-garbage-collector)) or a pinned heap with
`Pin`-like machinery (which adds a second reference type and a large conceptual
tax). The workarounds cover the cases, and the type checker's message names them.

**0.3 note.** The reference interpreter has no views in values and no `Rc`,
`Cell`, `Shared` or `unsafe` implementation, so the workarounds are target
semantics. Indices and an arena-like `List` are the only ones available today.

## 22.8 Other limitations

| Limitation | Consequence | Mitigation |
|---|---|---|
| No ad-hoc overloading | `print`/`format` are the only built-ins with generics; user functions cannot share a name | distinct names; the linter suggests one |
| `Text` concatenation in a loop is O(n²) | beginners can write slow builders | `TextBuilder`, `join`, and a lint for `+=` in loops |
| `Map` order is unspecified | output is non-deterministic | `sorted()`, `--deterministic` in the target design |
| Overflow checks cost a branch | slower numeric loops | `--overflow=wrap`, wrapping APIs |
| No `dyn` across the plugin ABI | plugin APIs use a dispatch table | `morrow-abi` defines one |
| No binary distribution of libraries | everything builds from source | reproducible builds and caching |
| Capability plumbing | one parameter through some call chains | target < 15% of functions |
| Monomorphisation code size | generic-heavy code grows | `@noMonomorphize`, `--opt=size` |
| Compile-time code can be slow | derives can dominate a build | fuel, caching, `--timings` |
| No hot reload of syntax | a long edit-build cycle for UI work | deterministic fast dev builds, `@derive(Table)`-style live data |
| Ecosystem cold start | no libraries on day one | bootstrap with C interop, official packages, generators |
| Documentation of effects in generated docs | readers must learn one new line format | cost badges, hover, one-line summary |

## 22.9 What would make us change the design

These are the kill criteria, repeated from
[00 §0.9](00-vision.md#09-what-would-make-this-design-wrong) because they belong in the limitations
chapter too:

1. > 5% of application functions need region annotations → inference failed.
2. > 15% of functions take a capability parameter → plumbing is viral.
3. > 1 in 20 realistic functions rejected by the borrow checker → mispriced.
4. 3× binary size versus C at 50k lines → monomorphisation must be reworked.
5. > 1 s incremental rebuild at 100k lines → the query architecture is wrong.

Each is measurable in the prototype, and each has a named fallback in
[20 §20.11](20-evolution.md#2011-what-we-would-do-if-the-thesis-fails). A design whose
failure conditions are not written down cannot be tested.
