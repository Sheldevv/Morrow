# 07 — Effects, capabilities and profiles

Status: **normative** for effects and capabilities; **unresolved** for full
effect polymorphism (§7.4) and the verifier (§7.7).

**Implementation status.** The reference interpreter accepts capability
parameters on `main` and implements `Fs` (`readText`, `writeText`, `exists`),
`Args` (`len`, `get`), `Clock` (`nowMillis`), `Assets` (`exists`, `readText`,
`entries`; embedded resources only, never the filesystem), and `Stdin`
(`readLine`, `readAll`, `readText`), `Stdout` and `Stderr` (`write`, `writeLine`,
`flush`). `Rng`, `Net`, `Process`, `Dyn` and `Gpu` parameters are accepted by the
checker but have no operations yet.
The effect set, profiles, policies and verifier below are design-only. There is
no `async` or `await` in Morrow; suspension is an effect, not syntax. The
reference interpreter does not sandbox `Fs` paths: the root restriction in §7.2
is design-only. Standard streams are available through the `Stdin`, `Stdout` and
`Stderr` capabilities and through the predeclared `std.io` helpers `input`,
`readLine`, `readAll`, `write`, `print`, `println`, `writeln`, `writeLine`, `eprint`,
`eprintln` and `flush`; these helpers are forbidden in `pure` functions.

Fallible functions declare `throws E`; a call returns its ordinary value and
propagates a typed failure. `Result<T, E>` is a separate explicit value type.
The two share `catch` and error values, but a `throws` call is not a `Result`.
Capability operations in the reference interpreter, such as `Fs.readText`, return
`Result` today; use `?` or `catch` on them.

## 7.1 Two axes, not one

Most "effect system" debates fail because they put two unrelated things on one
axis:

- **Authority** — what may this code *do to the world*? Read files, open sockets,
  spawn processes, load plugins.
- **Cost and control** — what may this code *do to the machine*? Allocate,
  suspend, block a thread, unwind, leave the type system.

A single annotation list tries to express both and ends up either too weak to
secure anything or too noisy for ordinary code. Morrow separates them.

> **Authority is a capability (a value). Cost is an effect (inferred).**

```morrow
fn loadProfile(id: UserId, fs: Fs) -> Profile throws IOError {
    let text = fs.readText("profiles/{id}.toml")?
    return Profile.parse(text)?
}

// Fs operations return Result; there is no ambient authority. Other fallible
// functions can declare `throws` and propagate a typed failure.
fn saveNote(fs: Fs, args: Args) throws IOError {
    fs.writeText("out/note.txt", "hello")?
    let first = args.get(0) ?? ""
    print("wrote for {first}")
}
```

- The function can read a file **because it was given `fs`**. There is no ambient
  file system.
- The function allocates and may block; the compiler knows that and records it.
  The programmer writes nothing.

The cost of this split: capabilities must be threaded through call chains that
need them (a "capability plumbing" cost, measured in
[00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)). The benefit: authority is visible in the
signature, unforgeable, revocable by construction, and enforceable by the OS
sandbox ([13](13-security.md)).

## 7.2 Capabilities

A capability is an unforgeable value of a nominal type that the runtime grants
at the program boundary. There is no constructor in safe code.

| Capability | Grants | Default in `app` | Revocable scope |
|---|---|---|---|
| `Stdout`, `Stderr`, `Stdin` | the three standard streams | **granted** | — |
| `Args` | command-line arguments | **granted** | — |
| `Clock` | wall-clock and monotonic time | **granted** | `Clock.fixed(t)` |
| `Rng` | cryptographic randomness | **granted** | `Rng.seeded(n)` |
| `Fs` | filesystem, restricted to a root | **granted, cwd only** | `fs.restrict(path)` |
| `Net` | outbound connections, listening sockets | **denied** | `net.restrict(hosts)` |
| `Env` | environment variables | **denied** | `env.restrict(keys)` |
| `Threads` | OS threads beyond the scheduler | granted in `app` | — |
| `Process` | spawning processes | **denied** | — |
| `Dyn` | loading native plugins | denied | `Dyn.sandboxed(policy)` |
| `Gpu` | GPU devices | denied | — |
| `Assets` | read-only embedded build resources | **granted** | build-time only |
| `Recover` | catching panics, `uncancellable` | denied | — |

Philosophy, stated so it can be argued with: **secure defaults beat explicit
grants**. A script that reads files in its own directory just works; a script
that opens a socket fails with a message that shows the manifest line to add.
Every default grant is listed in `morrow.toml` after the first run, so the
program's authority is a file in the repository, reviewable in a pull request.

```toml
[capabilities]
grant  = ["fs:read:./data", "fs:write:./out", "net:connect:api.example.com:443", "net:listen:127.0.0.1:8080"]
deny   = ["process", "dyn", "env"]
```

- **F-1.** Capability types are nominal, **`Copy`**, and have no public
  constructor. `Fs.new()` does not exist. Copying a handle copies permission
  within that handle's scope, never beyond it; the scope check happens at the
  call, so `fs.restrict(dir)` is a new, narrower value. Forgery requires
  `unsafe` and is audited.
- **F-2.** Restriction returns a new capability with a narrower scope; the old
  one is unaffected. `fs.restrict("./data")` cannot escape its root: paths are
  resolved and checked against the root, `..` is rejected after resolution, and
  symlinks are resolved inside the root only.
- **F-3.** A capability is `shareable` if its scope is thread-safe (`Fs` is,
  `Rng` is not, because a shared stream would interleave). Passing a capability
  to a task copies the handle with a scope restricted to that task's policy;
  the ambient grant is never transferred.
- **F-4.** Capability use is not an effect. Calling `fs.readText` does not change
  a function's effect set beyond allocation and blocking, because the authority
  is already in the type. This is the design that keeps ordinary signatures
  clean.

### Where `main` gets them

```morrow
fn main(fs: Fs, net: Net) throws AppError {
    let cfg = fs.readText("app.toml")?
    ...
}
```

`main`'s parameters are the program's requests. The runtime checks them against
`morrow.toml` at startup, before any user code runs, and exits with a clear
message if a grant is missing. A beginner's `fn main()` gets the default grants
and never sees this machinery; the moment they add `net: Net`, the compiler
emits the manifest entry as a fix-it.

### Scoped authority without dynamic scoping

The common "ambient context" need — a logger, a transaction, a request ID — is
served by parameter passing and lexical shadowing, not by thread-locals or
dynamic scope:

```morrow
fn handle(req: view Request, db: view Db) -> Response throws Error {
    let tx = db.begin()?
    defer tx.rollback()                    // no-op after commit
    let response = route(req, tx)?
    tx.commit()?
    return response
}

fn route(req: view Request, db: view Db) -> Response throws Error { ... }
```

- `Db` is an interface (a trait) with a real implementation and a test one.
  Dependency injection needs no framework: it is a parameter.
- A logger is a `Logger` value; tests pass a recording one.
- There is no `with`-style dynamic binding, no `Provider<T>` resolve, no
  service locator. This costs one parameter in signatures and buys local
  reasoning (P3).

## 7.3 The effect set

Five effects. Closed. No user-defined effects in v1.

| Effect | Means | Consequence | Where forbidden |
|---|---|---|---|
| `alloc` | may allocate from a heap region | can fail/block briefly | `realtime`, `core`, `embedded` (unless a static allocator is configured) |
| `suspend` | may pause the task at this call | requires a scheduler | `system`, `embedded`, `core` |
| `block` | may block the OS thread | needs the blocking pool | `realtime`, `embedded`, `core`; discouraged in `app` workers |
| `panic` | may abort/unwind | process or task death | `realtime`, `core`, `embedded` (panic = abort is allowed, `panic` effect is not) |
| `unsafe` | may break the type system's assumptions | requires an audit | `core` allows it; `realtime` and sandboxes forbid it |

`pure` is the absence of all five and the absence of capability use:

```morrow
fn total(prices: view List<Money>) -> Money pure {
    var sum = Money.zero
    for p in prices { sum += p }
    return sum
}
```

- `pure` may be written on a function or a function-type parameter.
- **F-5.** A `pure` function cannot call a non-`pure` function, use a
  capability, or panic. The error names the call that broke purity and the effect
  it introduced.
- **F-6.** Purity is checked on the *body*, not inferred from a lack of
  annotations: writing `pure` is a checked promise, and it is the only effect a
  programmer can name in source. Everything else is inferred and shown.
- Why only `pure` is nameable: naming individual effects invites
  `effects(IO, Alloc)` lists on every function (the proposal in the brief, and
  the reason Java's `throws` lists were abandoned). A single strong bound
  (`pure`) captures the cases that need a guarantee — hot loops, comptime,
  kernels, signal handlers — and the inferred set covers the rest for tooling and
  profiles.

## 7.4 Inference and its limits

Effects form a lattice: `pure` ⊂ `{alloc}` ⊂ `{alloc, block}` ⊂ … with `unsafe`
orthogonal. A call's effects are the union of the callee's effects and its own.
Inference is intraprocedural plus interface lookup: a function's effect set is
computed once and stored in its interface file, so it is exact across modules and
cheap.

**F-7. The higher-order limitation.** A call through a function *value* whose
effects are unknown is treated as `any` = `{alloc, suspend, block, panic}`. This
is sound and conservative. It means a generic function that takes a callback and
calls it is not `pure` unless the parameter is bounded `pure`:

```morrow
fn each<T, F: Fn(view T) pure>(items: view List<T>, f: F) pure { ... }
fn each<T, F: Fn(view T)>(items: view List<T>, f: F) { ... }   // may do anything
```

This is the `Fn`-bound story in Morrow: **purity is the only effect that
propagates through generics; every other effect is absorbed as "maybe"**. Failure
is the exception on the other side: `throws E` is part of the function type
([02 §2.3](02-types.md#function-types), [04 E-12a](04-errors.md#function-types-carry-error-sets)),
so error sets propagate precisely through function values. Generic functions over
an error set are design-only in 0.3. It is a real limitation
for `alloc`/`block`/`suspend`, not for errors. Full effect polymorphism (row variables and effect
unification) is specified as future work in
[22 §22.6](22-limitations.md#226-unresolved-decisions), with the risk that it makes
signatures and errors much worse. v1 chooses predictability.

Consequences to be honest about:

- A `realtime` build cannot pass an unbounded callback into a hot path; the
  error tells you to add `pure` or restructure. That is a feature (the guarantee
  is enforced), with a usability cost.
- Library authors of higher-order functions should offer `pure` variants where
  it matters (`List.map` has a `pure` bound when the element types allow it).
- The standard library is written so that all container operations are `pure`
  except allocation, which is tracked separately.

## 7.5 Effects in the toolchain

- **Docs.** `morrow doc` shows the inferred effects and capability parameters of
  every public item. A signature in the docs reads:
  `fn load(path: view Text, fs: Fs) -> Config throws IOError · alloc, block`.
- **IDE.** Hover on a call shows effects and capabilities; an inlay hint marks
  the first call in a function that introduces `alloc`.
- **Build.** A profile adds forbidden effects; a violation is a compile error
  naming the call chain from the function to the offending primitive.
- **Audit.** `morrow audit --effects` prints a table per package: which effects
  each public function can perform, and which capabilities it needs.

## 7.6 Profiles

A profile is a build-wide contract. It is not a dialect: the *language* is the
same; the profile narrows what the runtime may do and therefore which programs
are accepted. These build profiles (`core`, `embedded`, `realtime`, `system`,
`app`, `script`, `wasm`, `plugin`) are distinct from the source-level leniency
profiles in [02 §2.10](02-types.md#210-leniency-profiles-and-conversions):
leniency changes which documented conversions and error-isolation boundaries
are available, while a build profile restricts effects and capabilities.
Leniency cannot enable an effect, bypass a capability or relax a build profile;
`isolate` handles declared recoverable errors and does not catch panics
([04 §4.10](04-errors.md#410-leniency-and-fault-isolation)).

| Profile | Runtime linked | Forbidden effects | Forbidden capabilities | Typical use |
|---|---|---|---|---|
| `core` | none | `alloc`, `suspend`, `block` | all | kernel, bootloader, `_start` |
| `embedded` | static allocator | `suspend`, `block` | all but `Clock`, `Rng` | microcontroller |
| `realtime` | minimal | `alloc`, `suspend`, `block`, `panic`, `unsafe` | `Net`, `Process`, `Dyn`, `Gpu` | audio, control loops |
| `system` | allocator, threads | `suspend` | `Gpu` | CLI, server core, game engine |
| `app` (default) | GC, scheduler | none | none (policy still applies) | desktop, web service, mobile |
| `script` | JIT + GC | none | none | automation, REPL |
| `wasm` | wasm runtime | `block` | `Process`, `Dyn` | browser, edge |
| `plugin` | host-provided | host policy | host-granted only | loaded plugins |

**F-8.** Profile compatibility is monotone: a program that compiles for a
stricter profile compiles for every looser one (the *portability ladder*,
[00 §0.6](00-vision.md#06-the-portability-ladder)). The reverse may fail, with a diagnostic
that names the exact call and the three remedies.

**F-9.** A library cannot choose its caller's profile, but it can *require* one:
`[package] min-profile = "system"` marks a library that needs a scheduler, and
using it in a `core` build is an error at the dependency edge, before type
checking. This is the package-level analogue of an effect.

**F-10.** Profiles are checked, not trusted: `morrow build --profile core`
produces a binary whose runtime symbol table is asserted in CI to contain no
allocator, no scheduler, no unwinder.

## 7.7 Verification

`morrow verify` is a bounded static checker for contracts and refinements. In
v1 it handles:

- constant folding and interval analysis on integers;
- linear arithmetic over `Int`, `Float` with constant bounds;
- constructor invariants on `distinct` types;
- length relationships (`list.len()` after a `push`, `text.len()` of a concat);
- simple pre/post pairs (`ensures result >= 0`).

It does **not** reason about heap shape, concurrency, strings, or arbitrary
user functions. Anything it cannot prove is reported as a runtime check (which
the compiler retains in debug) or as `assumed` (with the contract's span). The
report is deterministic, so it can be a CI gate:

```text
verify: 41 obligations — 33 proved, 7 runtime, 1 assumed
  assumed: spec/payments.morrow:88 `requires balance >= 0` (opaque call `recompute`)
```

Full refinement types with an SMT backend are a research direction, not a v1
promise ([22 §22.6](22-limitations.md#226-unresolved-decisions)). The honest claim is:
**Morrow gives you cheap, useful refinements, not proof of correctness.**

## 7.8 What we rejected, and why

### Algebraic effects and handlers

Attractive: one mechanism for logging, transactions, DI, cancellation, mocking.
Rejected for v1 for four concrete reasons:

1. **Performance.** Handlers that resume must capture continuations (one-shot or
   multi-shot); in a systems language this means either CPS transformation
   (code size, opaque stacks) or stack copying (cost per perform). Both are
   acceptable in some designs, but "zero-cost abstraction" dies at the first
   handler.
2. **Inference and errors.** Effect rows need row polymorphism; inference in
   higher-order code produces errors that mention effect variables. This is
   exactly the complexity [02 §2.9](02-types.md#29-type-system-cost-budget) refuses.
3. **Local reasoning.** A handler installed in a caller can change the meaning
   of a callee's `perform` at a distance. That contradicts P3.
4. **The 90% cases have cheaper mechanisms.** Logging/DI = capability
   parameters. Transactions = a `Tx` value with `defer rollback`. Cancellation =
   structured scopes. Mocking = a trait object passed in.

The cost: some patterns (generators that yield, coroutine-style parsers,
user-defined control operators) need explicit state machines or a library. That
is the price of the guarantee, and it is recorded in
[22 §22.2](22-limitations.md#222-no-algebraic-effects-and-handlers).

### Implicit ambient effects

The alternative — no effects at all, infer nothing, let the profile assume the
best — is what most languages do, and it means a `realtime` build cannot be
checked and a `pure` guarantee is a comment. Rejected.

### Annotation-heavy effects (the `effects(IO, Alloc)` proposal)

Rejected: it duplicates what the type of a function already says (a `Fs`
parameter means it does I/O), it is noisy in 95% of code, and it invites the
Java checked-exception failure mode where users write `effects(any)` to silence
the compiler. `pure` is the one bound worth writing, because it is strong,
simple and locally checkable.

## 7.9 Summary in one example

```morrow
fn render(frame: view Frame, out: mut Stdout) -> Unit
    requires frame.width > 0
{
    out.write(frame.pixels)        // capability: authority to write
}                                   // effects: alloc (formatting), block (write)
```

- The `Stdout` parameter is why this can write.
- The absence of `pure` says it may allocate and block, which the tooling shows.
- The contract is checked in debug and proved where possible.
- Build with `--profile realtime` and this function fails to compile if it
  allocates; build with `--profile core` and it fails because `Stdout` needs an
  OS.

That is the entire effect and capability model: four ideas, one page, no
annotations in ordinary code.
