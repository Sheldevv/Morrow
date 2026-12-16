# 21 — Trade-off analysis

Status: **normative**. Twenty-six decisions, each with the problem, the real
alternatives, the choice, and why it fits Morrow. Where the choice is close, the
document says so and names the condition that would reverse it.

The point of this chapter is not to defend the design. It is to make the design
arguable by exposing where it could be wrong.

**Implementation boundary.** The reference interpreter implements 0.3 of the
syntax and data system: value semantics by eager copy, typed failure propagation,
`Result`, `Option`, records, maps, `Json`, pipelines and `for mut`. Copy-on-write,
regions, GC, tasks, effects, modules, traits, user generics and the native
backend are target designs, not current behaviour. The arguments below are about
the target; [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) is the
current matrix.

---

## 21.1 Value semantics with copy-on-write vs move-only values

**Problem.** Beginners expect `let b = a` to copy. Systems programmers expect it
to be free and not to copy.

**A. Move-only (Rust).** `let b = a` moves; `a` is dead. Free, explicit, and the
most common beginner error in Rust.

**B. Deep copy.** Simple mental model, disastrous for large data.

**C. Copy-on-write (chosen).** Copy is O(1) and shares; the first write after
sharing copies. `mut T` and uniqueness analysis remove the check where it is
provably unnecessary.

**Why.** The beginner's mental model is correct by default (values behave like
values), and the expert gets a visible, removable cost. The price is a refcount
per container, one branch per mutation, and an O(n) copy at the first shared
write — all reported by `--explain=cost`.

**Would reverse if** COW proves to cost more than 10% on the numeric and server
benchmarks even after elision. Then the default becomes move-only with explicit
`.clone()`, and the beginner story is repaired with better diagnostics instead.

**Current implementation.** The interpreter copies eagerly, so the observable
value semantics are correct and the performance claim is untested. COW is a
runtime target, not a shipped property.

### Iteration: copies by default

`for item in items` binds an immutable copy. A write to the copy is rejected, so
the loop cannot change the collection by accident. `for mut item in items` is the
explicit mutable form for `List` and fixed arrays: it binds a mutable place and
writes the value back after every pass. A structural change to the collection
during that loop is rejected, and mutating a `Map`, range or `Text` through the
loop variable is not offered. Mutation is therefore either a place in the
collection (`items[i].field = value`) or a visible `mut` loop.

## 21.2 Inferred parameter modes vs explicit views everywhere

**Problem.** Writing `fn f(x: &T)` teaches the cost but taxes every line.
Omitting it is friendly but hides copies.

**A. Explicit (Rust/Swift).** Visible, noisy, and correct at the API boundary.

**B. Fully inferred from the body.** Callers cannot know the cost without reading
the body; a signature that depends on a body is a maintenance trap.

**C (chosen).** Views are inferred at *call sites* (the compiler inserts them),
but parameter types are explicit in *declarations*. A view that escapes needs a
region label; everything else is call-scoped.

**Why.** Beginners never write `&` and never see a copy they did not ask for:
passing by value is COW O(1), and passing a view is inserted. Library authors
write views because the linter asks for it on public functions over 16 bytes.

**Current implementation.** Call-site view insertion is not built; parameters
are passed by value and `mut T` parameters are copied in and written back. The
0.3 checker checks the declared modes and direct-root aliases only.

**Would reverse if** the annotation rate for application code exceeds 5%
([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)). Then parameter modes become inferred for
private functions, with the mode shown by the IDE.

## 21.3 `mut T` instead of `&mut T`

**Problem.** `&mut` overloads three ideas: a mutable borrow, an exclusive
reference, and a mutable binding. Learners conflate them, and the error messages
are about punctuation.

**A. Rust's `&mut T`.** Proven, terse, confusing.

**B. `inout T` (Swift).** Reads well for parameters, but `inout` is a calling
convention, not a type; it cannot be stored or returned.

**C (chosen).** `mut T` is a type: exclusive, affine, invariant. `var` is the
binding keyword. They never collide.

**Why.** The error "cannot borrow `items` as write because it is borrowed as read
here" names two ideas in words the programmer wrote. It also makes `mut` mean
exactly one thing across the language: exclusive access.

**Cost.** `mut T` is less familiar than `&mut T`, and the language has one more
distinct token sequence to learn. Worth it: the confusion is the main cost of
Rust's memory model for newcomers.

## 21.4 No implementation inheritance

**Problem.** Code reuse across related types, and the framework patterns built on
base classes.

**A. Single inheritance + interfaces (Java, Kotlin, Swift).** Familiar;
fragile base class; `super` chains; layout is open.

**B. Multiple inheritance (C++).** Stronger reuse; diamond and layout
complexity; nearly everyone forbids it in style guides anyway.

**C (chosen).** No implementation inheritance. Traits with default methods,
composition with explicit forwarding, sum types.

**Why.** It removes four problems at once: the fragile base class, non-local
`super` control flow, the semver trap of adding a base method, and open layouts
that block devirtualisation. The cost is mechanical forwarding in designs that
would use inheritance.

**Would reverse if** the GUI and enterprise pilots show that forwarding exceeds
~20% of a codebase's lines. The minimal fix is a `delegate` clause in `extend`
blocks, not inheritance. See [22 §22.3](22-limitations.md#223-object-oriented-ergonomics).

## 21.5 Typed failure propagation, not `Result` at every call

**Problem.** Two error universes (exceptions and `Result`) double every API and
make `?` a bridge between them. A single `Result`-only universe avoids that, but
forces a wrapper at every throwing call, even where the caller has nothing useful
to do with the error.

**A. Exceptions only (Java, C#, Python).** Ergonomic, invisible in signatures
unless checked, requires unwinding.

**B. `Result` only (Rust).** Composable, zero-cost, viral and verbose; error-path
ergonomics vary by project.

**C (chosen).** Two related but distinct mechanisms. A function declared
`fn f() -> T throws E` has the ordinary call type `T`; a failure is a typed
signal that propagates to the caller. The call site must declare `E` in its own
`throws` set or handle it with `catch`. `Result<T, E>` remains an ordinary value
type: a function can return one when the failure is data that the caller stores,
compares or passes on. `?` unwraps a `Result` and passes a throwing call's value
through. `catch` handles both a signal and an `Err` value. Function types carry
their error set (`fn(..) -> T throws E`), and a function with fewer errors is
usable where a wider set is expected.

**Why.** The caller that can do nothing useful does not write a wrapper, and the
signature still tells the truth about failure. Code that needs to inspect the
failure chooses `Result` and pays for it locally. The error path is a return, not
unwinding.

**Cost.** Two ideas to teach. `?` on a throwing call is redundant, because the
call already propagates. Multi-error `catch` bindings are opaque in 0.3. There
is no `From`/`Into` adaptation: the callee's set must be a subset of the caller's
set, or the call must be caught. A stored function value keeps its error set, so
its type cannot silently widen.

**Would reverse if** call-site error-set checking causes more annotation work
than `Result`-only code, measured on the port corpus. The fallback is to make
`throws` sugar for a `Result` return, which is a breaking change and needs an
edition.

## 21.6 Capabilities for authority, effects for cost

**Problem.** Effect systems that try to model I/O produce noisy signatures;
permission manifests bolted onto a language are unenforceable at the type level.

**A. Effect rows for everything (`IO`, `Net`, `Alloc`).** Uniform, expressive,
noisy, and duplicates what types already say.

**B. Ambient authority + manifests (Android, browsers).** Zero signature noise;
the language cannot help.

**C (chosen).** Authority is a value (`Fs`, `Net`); cost is an inferred effect
(`alloc`, `suspend`, `block`, `panic`, `unsafe`). I/O is *not* an effect.

**Why.** It removes the annotation burden from 95% of code while making authority
visible where it matters, and it gives the OS sandbox a precise policy source.
The cost is capability plumbing ([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong), target
< 15% of functions).

## 21.7 A closed effect set

**Problem.** User-defined effects are powerful (they subsume dependency
injection, logging, transactions, async) and expensive (rows, handlers,
inference, error messages).

**A. Open effects with handlers.** One mechanism for everything; hard to reason
about locally; performance cliffs.

**B. No effects at all.** Simple; a `realtime` build cannot be checked and `pure`
is a comment.

**C (chosen).** Five built-in effects, inferred; `pure` is the only nameable
bound; authority handled separately by capabilities.

**Why.** The five effects are the ones that change *how code runs*; authority and
domain concerns have cheaper mechanisms. A closed set is auditable, testable, and
comprehensible. The cost is no user-defined control operators
([22 §22.2](22-limitations.md#222-no-algebraic-effects-and-handlers)).

## 21.8 No `async`/`await`

**Problem.** Function colouring splits ecosystems, forces libraries to be
written twice, and adds a concept before beginners need concurrency.

**A. `async fn` + `await` (Rust, JS, C#, Python).** Zero-cost futures, explicit
suspension points, cancellation points visible.

**B. Implicit suspension with stackful coroutines (Go).** No colouring, simple
code, per-task stacks, less control over suspension.

**C (chosen).** Suspension is an inferred effect; the default runtime uses
stackful tasks; there is no keyword.

**Why.** One language for sync and async, no rewrites when a function starts
suspending, and cancellation is structured instead of ad hoc. Cost: a stack per
task, and less control over exact suspension points (mitigated by `select`,
`withDeadline`, and the `suspend` effect shown in tooling).

**Would reverse if** stack-per-task memory proves prohibitive for high-connection
servers (target: 100k tasks under 512 MiB). The fallback is a stackless backend
with explicit `suspend` annotations, still without colouring the source.

## 21.9 Structured concurrency, no detached tasks

**Problem.** Detached tasks leak, outlive their dependencies, and make shutdown
and tests unreliable.

**A. Detached tasks (Go without `errgroup`, JS `void`).** Convenient; leaks and
zombie work.

**B. Structured only (chosen).** Every task is joined or cancelled at scope exit.

**Why.** Shutdown is a proof, not a hope; a request scope frees its arena; tests
do not leak. The cost is that long-lived background work must be created by the
runtime host, which is where it belongs.

## 21.10 Regions as the single memory abstraction

**Problem.** Languages bolt arenas, GC, refcounting and manual memory together
with different rules and different bugs.

**A. GC only (Java, Go).** Simple; no systems reach.

**B. Ownership only (Rust).** Precise; steep; arenas are external crates with
`unsafe` internals.

**C (chosen).** One abstraction (region) with policies (frame, arena, refcount,
runtime heap, static, foreign); the policy is chosen by the profile and the
programmer, and the checker tracks the label.

**Why.** It unifies four features into one concept and makes arena allocation a
*checked* feature rather than an unsafe optimisation. The cost is that region
inference must be good, or annotations leak into application code.

## 21.11 GC values cannot have destructors

**Problem.** Finalizers run user code at unpredictable times, resurrect objects,
deadlock with locks, and make resource release non-deterministic.

**A. Finalizers (Java, C#).** Last-resort cleanup; infamous.

**B. `IDisposable` discipline (C#).** Deterministic when used; a convention.

**C (chosen).** The type checker forbids `Shared<T>` where `T` has an observable
destructor. Resources are affine and deterministic; GC data is pure data.

**Why.** It makes the GC's behaviour completely predictable and removes a class
of bugs, at the cost of not being able to put a file handle inside a GC cycle.
That cost is rare and the fix (use `Rc`, or keep the resource outside) is
mechanical.

## 21.12 Nominal named types with structural record literals

**Problem.** Structural types are convenient for small records and terrible for
error messages, API evolution and performance. Nominal-only types make every
small data value require a declaration.

**A. Structural everywhere (TypeScript, Go interfaces).** Flexible; accidental
conformance; slow type checking at scale; huge error messages.

**B. Nominal everywhere.** Explicit conformance, clear errors, fast checking,
predictable evolution; small records need a name before they can be used.

**C (chosen).** A hybrid. `type Name = { ... }` is nominal. An object literal is
an anonymous structural record, and it converts to a named product only at a
typed boundary (annotation, parameter, return or field) when the field names and
types match exactly. Methods declared in `extend Name` resolve on a structural
record with the same fields; that is method lookup, not nominal identity. A
quoted key and a bare key are two spellings of the same field, and a bare name
without `:` is shorthand for `name: name`.

**Why.** The API is a name and a promise, while small local data stays short.
The conversion is visible at the boundary and there is no runtime choice among
types with the same shape. The cost is two rules to teach: structural records
for literals, nominal identity only after a typed boundary.

**Not in 0.3.** Inline record types in signatures (`fn f() -> { x: Int }`) and
the named `shape` declaration are absent. Write the fields inline in a `type`
declaration and use that name.

## 21.13 No higher-kinded types

**Problem.** Abstracting over containers (`Functor`, `Monad`) needs type
constructors as parameters.

**A. HKT.** Expressive; inference and errors become hard; few users need it.

**B. Associated types + concrete types (chosen).** Covers iterators, collections,
error handling and most generic code.

**Why.** The cost of HKT is paid by everyone who reads an error message; the
benefit is paid to library authors who can use workarounds. Recorded as a real
limitation in [22 §22.4](22-limitations.md#224-no-higher-kinded-types).

## 21.14 Refinements via contracts, not dependent types

**Problem.** Index bounds, non-empty strings, valid ports and sorted lists are
the 90% of "types that carry values".

**A. Dependent types (Idris, Lean, F*).** Maximum guarantee; undecidable
inference, incomprehensible errors, slow compilation.

**B. Contracts + a small checker (chosen).** `requires`/`ensures`, `distinct`
with `requires`, interval and linear arithmetic, runtime checks otherwise.

**Why.** Practical safety at bounded cost, with an honest report of what was
proved and what was not. The cost is that complex invariants are runtime checks
or tests.

## 21.15 Compile-time code in the language, typed, no macros

**Problem.** Code generation is necessary; token macros destroy tooling.

**A. Token macros (C, Rust).** Cheap to implement, powerful, hostile to IDE,
error quality and refactoring.

**B. A separate macro language (C++ templates).** Powerful; a second language.

**C (chosen).** `comptime` functions, const generics, typed derives, generators
as sandboxed programs. No token manipulation.

**Why.** Tooling and error quality are non-negotiable, and typed AST generation
covers the real use cases. The cost is that a DSL with unusual syntax needs a
generator instead of a macro.

## 21.16 `Int` is 64-bit everywhere

**Problem.** Native-width `int` causes overflow bugs that appear only on 32-bit
targets.

**A. Native width (C, Rust's `isize`).** Matches the machine; subtle bugs.

**B. 64-bit everywhere (chosen).** Predictable; 8 bytes on 32-bit targets.

**Why.** Predictability for beginners and across targets. Embedded code that
needs `i32` writes `i32` and gets a lint when it uses `Int` on a 32-bit target.

## 21.17 Optional semicolons with explicit continuation rules

**Problem.** Semicolons are noise; automatic insertion is a source of ambiguity
(JavaScript's `return` newline trap).

**A. Mandatory semicolons (Rust, C).** Unambiguous; visual noise.

**B. Significant newlines with heuristics (JS, Go).** Terse; surprising.

**C (chosen).** Newlines terminate, with a closed list of continuation rules;
`;` is accepted and the formatter removes it.

**Why.** The rule is printed in the manual and implemented in one function, so
errors do not depend on an algorithm the user cannot see. The cost is that an
unusual line break needs a pair of parentheses.

## 21.18 Indentation syntax as a project-wide token transform

**Problem.** Some teams want Python-like layout; supporting it must not create
two languages.

**A. Two parsers.** Guaranteed drift and doubled diagnostics.

**B. No indentation syntax.** Simple; a lost audience.

**C (chosen).** A lexer transform that inserts braces from indentation, before
parsing, with a source map; one style per project, set in the manifest.

**Why.** Identical ASTs mean identical semantics, diagnostics and formatter
behaviour. Per-project (not per-file) avoids mixed-style codebases. The cost is
an experimental feature with its own test burden, which is why it ships behind a
flag.

## 21.19 No mutable statics

**Problem.** Global mutable state causes data races, initialization-order bugs
and untestable code.

**A. `static mut`.** Convenient; unsound in safe code.

**B. Immutable statics plus synchronised types (chosen).** `static X: Atomic<..>`
or `Mutex<..>` is allowed; `static mut` does not exist.

**Why.** It removes a category of races and init bugs with no expressiveness
loss (atomics and mutexes cover the real cases). Cost: a global cache must be a
`Mutex`/`Once`, which is one line more.

## 21.20 Structural `shareable`/`mobile` instead of user `Send`/`Sync`

**Problem.** Thread safety should be derived from the data, not declared by hand.

**A. User-implemented marker traits (Rust).** Flexible; unsound impls are a
class of bug; unsafe needed for wrappers.

**B. Structural auto traits (chosen).** Derived from fields; `unsafe impl` only
for FFI with a documented argument.

**Why.** The common case is automatic and correct; the dangerous case is explicit
and audited. The cost is less flexibility for exotic types (raw pointers in
wrappers), which is exactly where audit attention belongs.

## 21.21 Profiles and the portability ladder

**Problem.** "Runs everywhere" usually means "compiles with a different subset
everywhere".

**A. One runtime everywhere.** Portable; impossible to drop into a kernel.

**B. Separate dialects per target.** Precise; fragmented.

**C (chosen).** Same language, narrower runtime contracts; monotone
compatibility (strict compiles on loose).

**Why.** Code written for the strictest profile runs everywhere, and moving up
never breaks. The cost is that some convenient code does not move down, which is
the correct answer and comes with a diagnostic.

## 21.22 No stable language ABI

Discussed in [20 §20.5](20-evolution.md#205-abi-policy). The alternative (freeze an ABI in
v1.0) trades long-term design freedom for short-term binary distribution, and
Morrow cannot afford the former while the memory model is still unproven.

## 21.23 No package feature flags

Discussed in [12 §12.3](12-modules.md#123-packages). Feature unification is the
largest source of untested code in Rust's ecosystem. Optional functionality is a
separate package; conditional compilation is only by target and profile.

## 21.24 A bare trait name in type position is an error

**Problem.** Implicit boxing hides cost and surprises performance work.

**A. Implicit `dyn` (Swift protocols, Go interfaces).** Convenient; invisible
cost.

**B. Required `dyn` (chosen).** One keyword, visible cost, better errors.

**Why.** The error message is the teaching moment, and the fix-it gives both
options with their costs. Cost: one keyword.

## 21.25 No implicit numeric conversion by default, no `?.`, no ternary, no placeholder lambda

Each is a small convenience with a large cost:

- **Implicit numeric conversion** hides a real bug class (float money, integer
  division) and makes inference and errors worse. The default stays exact.
  Configurable leniency ([02 §2.10](02-types.md#210-leniency-profiles-and-conversions))
  permits only opt-in widening and convenience conversions with lexical scope;
  it never adds implicit narrowing or changes integer division.
- **`?.`** hides a closure and produces type errors that span two invisible
  functions; `??` and `match` cover the cases.
- **Ternary `?:`** duplicates `if` expressions with worse readability.
- **Placeholder lambdas** (`.field`) collide with enum variant shorthand and make
  the grammar ambiguous. Five characters saved, one ambiguity avoided.

## 21.26 Determinism as an opt-in profile

**Problem.** Concurrent programs are non-deterministic, which makes failures
unreproducible.

**A. Deterministic by default.** Safe; slow, and incompatible with real
parallelism.

**B. Not deterministic, ever.** Fast; debugging is guesswork.

**C (chosen).** A build mode that enforces single-threaded seeded scheduling,
ordered containers, injected clock/randomness, and forbids real threads. It is a
testing and verification mode.

**Why.** Reproducible concurrent failures are worth a lot, and the mode is
enforced by the compiler rather than by discipline. The cost is a separate CI
run and a program that behaves differently (fewer resources) under the mode.

---

## 21.27 Features deliberately absent

| Feature | Why it is absent |
|---|---|
| `null` | `T?` makes absence explicit and composable; null is a billion-dollar mistake with no remaining defenders |
| Implementation inheritance | §21.4 |
| Token macros | §21.15 |
| Operator overloading outside traits | Precedence and readability; the trait set covers the useful cases |
| `goto`, labels beyond loops | Readability; labelled `break`/`continue` covers the rest |
| Implicit conversions (numeric, `Text`↔`CStr`, `T`↔`dyn`) | Hides bugs and costs |
| Exceptions with unwinding | §21.5 |
| Finalizers | §21.11 |
| Runtime reflection by default | Size, predictability, tree-shaking |
| `static mut` | §21.19 |
| Global variables of any kind | Testability, races, local reasoning |
| Class/interface/struct keywords | §05 |
| `switch` fallthrough | A bug factory; `match` is exhaustive |
| C-style `for` | `for .. in` covers it without three-clause confusion |
| Ternary operator | `if` expression |
| Multiple return values (tuple syntax covers it) | One way to do it |
| `friend`/`protected` visibility | §05.7 |
| Macro-based build scripts | Generators, sandboxed and typed |
| Feature flags | §21.23 |
| Stable language ABI | §21.22 |
| Implicit `dyn` | §21.24 |

## 21.28 Features that stay optional

| Feature | Default | Opt-in |
|---|---|---|
| Garbage collection | on in `app` | off by profile |
| Stackful tasks | on in `app` | off by profile |
| Determinism | off | `--deterministic` |
| `unsafe` | available | forbidden by profile/capability |
| `Json` | available in `app`/`script` | forbidden elsewhere |
| Contracts at runtime | on in debug | off in release, `@alwaysCheck` for exceptions |
| Indent syntax | off | per project |

## 21.29 Features that belong in libraries

GUI, graphics, audio, image codecs, ML, databases, regex, XML, templating, CLI
parsing, HTTP frameworks, ORMs, serialisation formats beyond JSON/TOML, and
cryptographic protocols beyond the primitive set. The inclusion test is in
[14 §14.1](14-stdlib.md#141-four-tiers-one-rule-each).

## 21.29a The open-ended list, triaged

The brief asks whether a long list of advanced features belongs in the language.
Here is every item, with a verdict and the reason. **Library** means it is
expressible with no new rules; **official package** means it ships from the
project but not from the compiler or `std`; **rejected** means the cost is not
worth it.

| Feature | Verdict | Use case | Cost if built in |
|---|---|---|---|
| Refinement types | **language**, limited | ports, non-empty text, index bounds | only decidable checks; an SMT dependency would hurt determinism |
| Dependent types | **rejected** | lengths tied to values | inference and error messages become unusable |
| Linear/affine types | **language** (affine values, `Drop`) | files, locks, capabilities | already the default for non-`Copy` types |
| Ownership types | **language** (regions) | memory without GC | the borrow checker's learning curve |
| Effect system | **language**, closed set | forbid `alloc`/`block` in a profile | five effects; user effects rejected |
| Algebraic effects | **rejected** | generators, mocking, DI | continuations, row inference, non-local handlers |
| Session types | **library** on channels | protocol-safe networking | a type-level state machine per protocol |
| Units and dimensions | **stdlib** (`Quantity`) | physics, engineering | no literal syntax; operators carry dimensions |
| Compile-time reflection | **language** (`comptime`) | derives, tables | fuel, caching, build time |
| Hygienic macros | **rejected**; typed derives instead | code generation | tooling and error quality collapse |
| Structural typing | **records only** | quick record literals | named types stay nominal; structural traits and accidental conformance are rejected |
| Type-state programming | **pattern** (`distinct` + sealed traits) | protocol builders | no dedicated syntax; a lint checks transitions |
| Formal verification | **external** | safety-critical proofs | not a language feature; `verify` covers contracts |
| Proof-carrying code | **unresolved** | untrusted plugins with proofs | no toolchain or ecosystem exists |
| Contracts | **language** | pre/postconditions on APIs | runtime checks; verifier limits |
| Symbolic execution | **external tool** | test generation, bug finding | compiler scope explosion |
| Automatic differentiation | **official package** | ML, optimisation | tapes and dual numbers, not language rules |
| Reactive primitives | **library** | UI, streams | a framework, not semantics |
| Dataflow programming | **library** | signal processing | conflicts with the task scheduler's model |
| Distributed abstractions | **library** | clusters, RPC | every system has a different failure model |
| Transactional memory | **library** | concurrent structures | hardware support is uneven; `Mutex` composes |
| Hardware-aware programming | **language** (`@layout`, volatile, intrinsics) | drivers, SIMD | target-specific; already in `core` |
| SIMD | **stdlib** (`Vector<T, N>`) | numeric kernels | portable subset; intrinsics are a package |
| GPU execution | **language subset**, v2 | compute kernels | a second memory model to specify |
| Vectorised collections | **stdlib** | data processing | none beyond SIMD |
| Zero-copy serialisation | **stdlib** for JSON, packages otherwise | services, IPC | format-specific; only JSON is universal |

That is the whole list from the brief, decided. The rule behind every row: a
feature enters the language only if it changes what programs are *allowed* to do
or what the compiler can *prove*; otherwise it is a library.

## 21.30 Attractive but rejected

- **Dependent types.** The error-message and compile-time cost is unbounded; the
  practical cases are covered by refinements.
- **User-defined algebraic effects.** Performance and local reasoning
  ([07 §7.8](07-effects.md#78-what-we-rejected-and-why)).
- **A fully structural type system.** Anonymous record literals are structural,
  but names and trait conformance stay nominal. Full structural typing is better
  for prototypes and worse for everything after the prototype.
- **Implicit async.** Hidden suspension points can be a latency bug; Morrow
  infers them but *shows* them, and keeps `suspend` in the effect set for the
  profiles that must forbid it.
- **A visual/graphical language.** Accessibility and tooling lose more than
  learnability gains.
- **Gradual typing as a spectrum.** `Json` as a data type preserves the static
  promise ([02 §2.3](02-types.md#json-and-dynamic-data)).

## 21.31 Trade-offs that cannot be eliminated

1. **Safety vs control.** Every safe abstraction can be too strict; every escape
   hatch can be misused. Morrow bounds the escape to `unsafe`, and audits it, but
   the tension remains.
2. **Inference vs predictability.** More inference means fewer annotations and
   more "why did it infer that?" moments. Morrow's local inference is the
   compromise.
3. **Abstraction vs cost visibility.** `dyn`, COW and contracts all hide
   something; the design's answer is to make the hiding visible in the type or
   the lint, not to pretend it is free.
4. **Compile time vs optimisation.** Whole-program analysis buys speed and costs
   rebuild time; the dev/release split is the compromise.
5. **Convenience vs security.** Default-granted filesystem access is convenient
   and less safe; the manifest and `--sandbox` are the escape.
6. **Ecosystem size vs coherence.** A registry grows faster than a language can
   absorb; the one-word and three-level tests are the only defences.
7. **Universality vs excellence.** A language that serves everyone is at risk of
   serving no one well. Morrow's answer is that the *runtime* varies by profile
   while the *semantics* do not — but the risk is real, and
   [24](24-evaluation.md) scores it honestly.
