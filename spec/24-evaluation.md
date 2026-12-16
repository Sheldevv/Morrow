# 24 — Final evaluation

Status: **design-time estimate**. The v0.3 reference toolchain exists for a
subset of the language and four execution models, but nothing here is a
benchmark or a user study: the scores judge the target design, not the current
implementation. They are against the thirteen criteria in the brief, on a 1–5
scale, with the reasoning and the cost that produced them. A perfect score would
be a red flag, so there are none.

## 24.1 Scorecard

| Category | Score | One-line justification |
|---|---|---|
| Learnability | **4.0** | The first week is easier than Rust or C++ and harder than Python; the memory model stays hidden until it is needed, but capability parameters appear early |
| Readability | **4.5** | One way per idea, `mut T`/`var` split, no implicit conversions by default (opt-in leniency is explicit and lexically scoped), no properties; the cost is `mut` in many signatures |
| Type safety | **4.5** | Strong inference, exhaustive sums, typed error sets, no null; weaker than dependent types, no HKT |
| Memory safety | **4.5** | Safe code is memory- and race-safe; `unsafe` and FFI are audited boundaries; stack overflow and leaks-by-cycle remain |
| Performance | **4.0** | Structurally competitive with Rust/C on numeric and parsing code; COW and GC cost real percentages in application code |
| Resource efficiency | **4.0** | `core`/`embedded` produce tiny static binaries with no runtime; `app` binaries carry a GC and scheduler |
| Expressiveness | **4.0** | Records, sums, traits, closures, generics, contracts; no HKT, no inheritance, no user effects |
| Concurrency | **4.5** | Structured, race-free, no colouring, deterministic replay; stack-per-task and cancellation-safety discipline cost something |
| Interoperability | **3.5** | C is excellent, C++ is generated shims, managed runtimes go through embedding; no transparent interop |
| Tooling | **4.0** | One integrated toolchain is designed; only the CLI and interpreter are built, so the score is for design quality |
| Portability | **4.5** | One language across kernel, embedded, native, Wasm, script; Wasm tasks and GPU delayed |
| Security | **4.5** | Capability-typed authority, secure defaults, OS sandbox mapping, reproducible builds; supply chain is mitigated, not solved |
| Maintainability | **4.0** | Editions, semantic interface hashing, no feature flags, spec-first; 47 keywords and a sizable feature surface are a long-term risk |
| **Average** | **4.2** | |

## 24.2 Why these scores, category by category

### Learnability — 4.0

The beginner path is genuinely short: `fn main() { print("Hello") }`, then
values, loops, collections. No ownership, no lifetimes, no `async`. The
[19](19-learning.md) curriculum never asks for a concept whose only purpose is to
satisfy the compiler, and the compiler inserts views at call sites.

Where it loses a point: **capabilities appear at stage 9**, but a beginner who
reads any realistic example meets `fs: Fs` in `main` on day one. `Fs` is a new
noun, and it is unavoidable in a security-first design. The mitigation (default
grants, `fn main()` working out of the box) covers the very first program but not
the first file-reading program. Python is easier; that is the price of the
guarantee.

A second cost: the three-level story takes a chapter to explain. A language
whose *identity* needs a chapter is one whose elevator pitch is weak. The pitch
is "the same language from scripts to kernels", which is clear; the mechanism
takes longer.

### Readability — 4.5

The wins are structural, not cosmetic:

- `var` and `mut T` are different words for different ideas, so `&mut`-style
  confusion cannot occur.
- No implicit numeric conversion by default, no `?.`, no properties, no custom
  operator precedence, no token macros: reading a line tells you what it does.
  Leniency attributes are visible at the scope where a conversion applies.
- `throws E` in the signature, `?` at the call, `catch` at the handler: one
  error model, visible in three places.
- `dyn` is required, so the cost of dispatch is in the type.

The loss: `self: mut T` is repeated in every mutating method (Rust has the same
issue with `&mut self`), and capability parameters add nouns to signatures. A
function header can be long; the design accepts length in exchange for
information.

### Type safety — 4.5

Local bidirectional inference with mandatory parameter types gives excellent
errors and fast checking. Sums are exhaustive; `Option` replaces null; failure
is typed and checked at every call through declared error sets, while `Result`
stays an explicit value. Invariance avoids variance puzzles.

Missing the top score: no HKT (so container abstraction is per-type), no
dependent types (so value-indexed invariants are runtime checks), and refinement
checking is cheap rather than complete. These are deliberate
([21 §21.13](21-tradeoffs.md#2113-no-higher-kinded-types)–21.14), but they are real
limits on what a library author can express.

### Memory safety — 4.5

Safe code has no use-after-free, double free, dangling view, out-of-bounds access
or data race. The four escapes are typed, visible and audited. `unsafe` requires
a safety comment and is inventory-listed. The aliasing model is dynamically
verifiable in debug.

Not a 5:

- **Stack overflow** is an abort, not a type error; deep recursion in a server can
  kill a thread.
- **Cycles with resources** are inexpressible in GC data (a feature) but that
  means `Rc` cycles leak, and the type system does not flag the leak.
- **`unsafe` and FFI** are where the guarantees stop, and no amount of design
  removes the trust.
- **Leaks in general** are not prevented (a `mem::forget` equivalent exists for
  affine values via `ManuallyDrop`-style APIs), because preventing leaks would
  forbid too much.

### Performance — 4.0

Structurally:

- numeric and parsing code uses the same representations as Rust/C, with
  `noalias` from exclusive views and no GC barriers unless `Shared` is used;
- monomorphisation, MIR inlining, PGO, LTO, SIMD and bounds-check elimination are
  planned;
- error paths are returns, not unwinding;
- `system` and `core` have no GC.

The costs that keep it from 5:

- COW: a branch per mutation and an O(n) copy at the first shared write;
- `dyn` is a real indirect call, and the language makes you write it;
- overflow checks by default;
- stack per task;
- the borrow checker's restrictions can force copies that Rust would avoid with
  lifetimes (`clone` in a loop is the classic).
- no measurement exists, so the score is for the *plan*, not the result.

### Resource efficiency — 4.0

`profile core` links no allocator, no scheduler, no unwinder; `hello world` is
asserted by symbol allow-list. Unused components are not linked. Binaries in
`embedded` are static with fixed memory.

`app` binaries carry a GC and a scheduler, which is the point of the profile but
costs tens to hundreds of KiB and a runtime init. A GUI app will not be as small
as a C one, and no design can make it so while keeping a tracing collector.

### Expressiveness — 4.0

Records, sums, traits, generics with const parameters, closures, contracts,
errors as values, regions, tasks, FFI. Multiple paradigms in one type system:
procedural, functional (iterators, closures, immutability by default),
object-oriented (traits, encapsulation), data-oriented (`Table`, layout
attributes), generic, metaprogramming (comptime, derives).

Missing: HKT, inheritance, user-defined effects, dependent types, ad-hoc
overloading. Each absence is defended, and each costs some designs.

### Concurrency — 4.5

The strongest part of the design after memory:

- no function colouring;
- data-race freedom by the same rule as aliasing;
- structured scopes, so no lost tasks;
- cancellation that runs cleanup;
- deterministic replay for debugging;
- no hidden event loop, and no scheduler if unused.

Deductions: a stack per task caps the task count at high memory; cancellation
safety is a discipline that libraries must document; `select`/channels are
library features, so the API surface is larger than Go's; and real-time
scheduling is not provided ([22 §22.5](22-limitations.md#225-hard-real-time-guarantees)).

### Interoperability — 3.5

C is first-class: bindgen, `@layout(c)`, `Foreign<T>`, `@own`, callback safety,
ABI checks per target. C++ is a generated C shim, which is honest but limited.
Rust and Swift are C-ABI neighbours.

Managed runtimes (JVM, CLR, Python, JS) go through an embedding API with explicit
conversions. That is the right engineering answer and a worse developer
experience than GraalVM or Kotlin's JVM interop. There is no transparent object
model sharing, and the spec says so rather than pretending.

### Tooling — 4.0

The design is integrated: one binary, one formatter, one linter, an LSP over the
compiler's queries, task-aware debugging, deterministic replay, profiling that
understands allocations and regions, and diagnostics specified down to the
rendered text.

The reference CLI, checker, interpreter, bytecode VM, native C backend, fused
builder and diagnostics exist. v0.5 adds a package manager with local and
HTTP(S) registries, `.mpk` packages, lockfiles, headers, signatures, declarative
toolchains, externally executed plugins, a language server, a unified website
and a hosted website and registry API. The formatter, linter, debugger and
profiler do not. The score is 4, not 5, because most of the surface is still
design, and because the diagnostic quality bar (every error code with a
rendered-text test, every fix-it machine-applicable) is expensive to sustain as
features land. A language's tooling is as good as its worst common error, and
that is a moving target.

### Portability — 4.5

One language and one semantics across `core`, `embedded`, `system`, `app`,
`script`, `wasm`, plus a monotone portability ladder. Cross-compilation is a
first-class command with declarative targets and sysroots.

Delayed: Wasm tasks (v1 has no suspension), GPU (v2), and some platform sandboxes
(Linux and macOS first; Windows later). The ladder means code written for
`core` runs everywhere, which is the stronger portability property.

### Security — 4.5

Authority is a value, defaults are narrow, the OS sandbox is derived from the
capability set, plugins get a policy and a stable ABI, `unsafe` is an effect and
an audit inventory, builds are reproducible, and the registry is content-addressed
with immutable versions.

Not a 5 because:

- a dependency granted `Net` can misuse it;
- side channels are out of scope;
- a compromised compiler or registry account is mitigated, not prevented;
- the transparency log and signing are roadmap, not built;
- capability plumbing can tempt teams to grant more than they need, and no type
  system prevents a bad policy.

### Maintainability — 4.0

Editions with migration lints, two-edition support, semantic interface hashing,
`semver-check`, no feature flags, no unstable features in stable compilers, a
normative spec with a second implementation as an acceptance criterion.

The risk: **47 keywords and a large feature surface**. Morrow refuses a lot, but
what it keeps (regions, effects, capabilities, derives, profiles) is still more
than a small language. Conceptual drift is the long-term threat, and the
"removal budget" in [20 §20.10](20-evolution.md#2010-keeping-the-identity) is a
promise, not yet a track record.

## 24.3 Where Morrow excels

1. **One language across the whole difficulty range.** The three-level mechanism
   is the design's genuine contribution: not a feature, a way of pricing
   guarantees.
2. **Memory as one abstraction.** Regions unify borrows, arenas, GC and foreign
   memory, and arena allocation is safe and checked.
3. **Error handling without a second universe.** Typed failure propagation keeps
   `throws` visible and does not wrap every call, while `Result` stays available
   as an ordinary value. Both paths are returns, not unwinding.
4. **Authority as a type.** Capabilities make security a signature-level
   property, and the same set drives the OS sandbox.
5. **Concurrency without colouring**, with race freedom and deterministic replay.
6. **Costs that are visible or absent**: `mut T`, `dyn`, `Shared`, `Arena`,
   explicit effects, cost badges in docs.

## 24.4 Where Morrow compromises

1. **Performance in application code** pays for COW and, in `app`, a GC. The
   expert escape is real but local.
2. **OO ergonomics** pay for the absence of inheritance: forwarding is manual.
3. **Interop with managed runtimes** is honest but clunky.
4. **Capability plumbing** adds a parameter to some call chains.
5. **No HKT and no user effects** limit library abstraction, in exchange for
   error quality.
6. **A stack per task** caps cheap concurrency at very high task counts.
7. **Compile-time evaluation** can dominate a build if abused; budgets help, they
   do not solve it.
8. **Ecosystem** starts at zero; a language is a network good, and the design
   cannot substitute for libraries.

## 24.5 What remains genuinely difficult

- **The borrow checker's long tail.** The first 90% of code is fine; the last 10%
  (graphs, caches, self-reference, callbacks that re-enter) needs the three
  escapes and a chapter of teaching. The 0.3 checker has only parameter modes and
  direct-root alias checks; the real analysis is still a target.
- **Proving the annotation-rate claim.** It is the central empirical bet
  ([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)) and only a prototype can settle it.
- **Making `realtime` credible.** No unbounded primitives is necessary, not
  sufficient; WCET is a separate research problem.
- **Growing an ecosystem without dilution.** A registry rewards novelty; the
  language's identity depends on restraint.
- **Keeping diagnostics excellent at scale.** Every feature adds error paths;
  every error path needs a test, a code, and a fix. This is a permanent tax.
- **Governance and funding over a decade.** The technical plan is the easy part.

## 24.6 The verdict

Morrow is a coherent language, not a feature list. Its central mechanism — one
semantics, three levels of proof, with authority as a value and cost as an effect
— is defensible, implementable, and different from "Rust with a GC" or "Kotlin
with better performance". Its memory model is the most novel part and the most
likely to need revision; its error and capability models are the safest bets; its
tooling promises are the largest debt.

If the implementation reaches the five gates in
[00 §0.9](00-vision.md#09-what-would-make-this-design-wrong), it will be a language a beginner can learn,
an application developer can ship in, and a systems programmer can drop into
without leaving. The reference interpreter is the first step, not that result. If it misses them, the fallback in
[20 §20.11](20-evolution.md#2011-what-we-would-do-if-the-thesis-fails) is a smaller
language with the same error model and capabilities — still worth building, and
honestly labelled.

That is the most a design document can claim, and it is more than most do.
