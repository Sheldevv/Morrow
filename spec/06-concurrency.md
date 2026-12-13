# 06 — Concurrency and parallelism

Status: **normative** for the task model and the safety rules; **design sketch**
for GPU execution.

## 6.1 The two decisions that shape everything

Every concurrency model is a bundle of decisions, but two dominate:

1. **Is suspension visible in the type?** If yes, functions acquire colours
   (`async`), libraries are split in two, and beginners meet `await` before they
   meet a loop. If no, the runtime must be able to pause a task that looks like
   ordinary code.
2. **What makes shared memory safe?** Either a global lock discipline
   (unenforceable), an ownership/type discipline (Rust), or hiding all sharing
   behind message passing (Erlang/Go-ish, with escape hatches).

Morrow chooses: **suspension is an inferred effect, not a type colour**, and
**mutation requires uniqueness or synchronisation, statically**. The second is
the same rule as [03 M-4](03-memory.md#the-borrow-rules) — there is no separate
concurrency model to learn.

## 6.2 Tasks and scopes

```morrow
fn fetchBoth(net: Net, a: &Text, b: &Text) -> (Page, Page) throws HttpError {
    scope {
        let pa = spawn { http.get(a, net) }
        let pb = spawn { http.get(b, net) }
        return (pa.value()?, pb.value()?)
    }
}
```

- `spawn { block }` creates a **child task** of the current scope and returns
  `Task<T, E>`.
- `scope { }` (optionally named `scope name { }`) is a structured concurrency
  scope. It MUST join or cancel every task it started before it returns.
- `task.value() -> T throws E, Cancelled` joins and propagates both the task's
  error and cancellation.
- `task.cancel()` requests cancellation and returns immediately; `task.value()`
  still joins.
- **C-1.** A task cannot outlive its scope. There is no `detach` in safe code.
  Long-lived background work is created by the runtime host (a server's accept
  loop, a UI's event loop), not by a library function that secretly spawns.
  This is the property that makes shutdown, tests and leak-freedom tractable.
- **C-2.** A `Task<T, E>` is affine. Dropping it without joining is legal; the
  scope then **cancels it and waits for its cleanup**. Its error, if any, is
  discarded and the `unjoined-fallible-task` lint warns. The rule is
  deliberately not "implicitly propagate": a scope's type must not depend on
  whether someone remembered to join.
- **C-3.** If the scope body throws, panics, or is cancelled, siblings are
  cancelled and awaited before the scope exits. The cleanup ladder
  ([03 M-14](03-memory.md#the-borrow-rules)) runs in every task.

`scope` is an expression; its value is the value of its block:

```morrow
let total = scope {
    let a = spawn { sum(left) }
    let b = spawn { sum(right) }
    a.value()? + b.value()?
}
```

### Parallel helpers

The ninety-percent cases are in the standard library, written once, correctly:

```morrow
let sizes = par.map(files, |f| f.size())?          // order matches input
par.forEach(images, |img| img.resize(800, 600))
let total = par.reduce(values, 0.0, |a, b| a + b)  // order-independent only if the op is
let first = Task.race([|u| fetch(u), |u| fetch(mirror)])  // cancels the loser
```

**C-3a (the split rule).** `par.map` and `par.forEach` split a `mut List<T>` into
contiguous, non-overlapping range views (M-26) and move one view into each task.
This is safe because the views are disjoint by construction: the split is
computed from the length, not from user input, and the compiler checks that no
other view of the list is live across the call. A user-written `spawn` cannot
fabricate this: it must pass an explicit `list.viewMut(a..<b)` whose bounds the
checker can see.

**C-4.** `par.map` and `par.forEach` preserve input order in their results and
in side effects' *observable* completion (the tasks may finish in any order, but
results are placed by index). `par.reduce` requires an associative operation
(documentation obligation) and reduces in a fixed tree order, which makes float
sums reproducible for a fixed thread count.

## 6.3 The scheduler

| Profile | Execution model |
|---|---|
| `app` | M:N scheduler: N worker OS threads, M stackful tasks, work stealing |
| `system` | No scheduler. `spawn` is unavailable. OS threads only |
| `embedded`, `core` | No scheduler, no threads |
| `wasm` | Single-threaded, no tasks in v1 (see §6.9) |

- **Stackful coroutines.** A task has its own stack (2 KiB initial, growable,
  freed on exit). Suspension saves registers and switches stacks; a suspend and
  resume costs roughly a function call plus a stack switch, not a state-machine
  reconstruction. This is the price of having no function colouring, and it is
  paid per task, not per call: the common case (a task that never suspends) costs
  one stack.
- **Work stealing.** Each worker has a deque; `spawn` pushes to the local deque;
  idle workers steal half. This gives locality for fork-join trees and scales to
  the core count without a central queue.
- **Blocking.** A call with the `block` effect, made from a task in a scheduler
  profile, is executed on a **blocking pool** (a separate thread pool sized by
  the runtime), and the task suspends until it completes. This is why `block` is
  an effect: the compiler knows which calls may park a thread, so the runtime can
  move them off the workers. A call with `suspend` but not `block` (channel,
  socket) suspends in place.
- **No hidden event loop.** The scheduler exists only in profiles that link it,
  and only if the program contains a task. A program with no `spawn` and no
  `suspend` links no scheduler at all ([10 §10.2](10-runtime.md#101-the-runtime-is-a-menu)).
- **Thread control.** `Threads.spawn` gives an OS thread with no scheduler
  interference; `thread.pin(core)` requests affinity (best effort, reported by
  `morrow doctor`); `thread.yield()` is a scheduling hint. These are capabilities,
  so a library cannot create threads unless it was given `Threads`.

## 6.4 Failure and cancellation

```morrow
scope {
    let t = spawn {
        defer log.info("cleanup")
        download(url)?          // cancellation is observed here
        process()?
    }
    ...
}
```

- **C-5 (cancellation).** Cancellation is cooperative and *observable at every
  suspension point*, at `cancel.check()`, and at the start of every loop
  iteration that contains a suspension point. It is **not** an error in the
  callee's error set; it surfaces as `Cancelled` from `Task.value()` and cannot be
  caught by `catch` ([04 E-4](04-errors.md#43-propagation-and-catching)). Cleanup
  runs. Code that must complete regardless uses `uncancellable { }`, which is a
  capability-gated block (`Recover`) and is reported by the audit tool.
- **C-6 (failure).** A panic in a task cancels the scope's siblings, waits for
  them, then resumes the panic in the parent. A thrown error propagates through
  `value()`. There is no "unhandled task error" state.
- **C-7 (cancellation safety).** A function that suspends may be cancelled
  between any two suspension points. The standard library documents which
  operations are cancellation-safe (they either complete or have no effect);
  `fs.write` is safe, `Channel.send` is safe, user code is responsible and the
  `cancel-safety` lint flags a `defer` that depends on completion.
- **C-8 (deadlines).** `withDeadline(Duration.millis(200), || ...)` and `withTimeout` are
  library combinators built on cancellation; there is no keyword, because a
  timeout is just a cancelled scope. Their type is
  `fn<T, E>(Duration, fn() -> T throws E) -> T throws E, Timeout`, which is why
  failure has to be part of a function type ([02 §2.3](02-types.md#function-types)).

## 6.5 Data-race freedom

**C-9.** A data race is impossible in safe code. The proof is short:

1. Mutation requires a `mut` view (M-4) or an interior-mutable type (M-11).
2. A `mut` view cannot cross a task boundary: `spawn`'s closure must be
   `mobile`, and a `mut` view captured into a task would alias the parent's
   place. The checker rejects the capture. The single exception is a **disjoint
   range view** ([03 M-26](03-memory.md#the-borrow-rules)): a write view of
   elements `a..<b` that provably does not overlap any other live view may move
   into a child task. `par.map` and `par.forEach` are built on exactly this
   rule.
3. A read view cannot cross unless the referent is `Shareable`, which by
   definition contains no unsynchronised mutable state.
4. Everything else crosses by **move** (ownership transfer) or by `Shared<T>`
   with `T: Shareable`.
5. `Atomic` and `Mutex` provide the only cross-thread mutation, and their APIs
   are safe by construction.

Two derived auto-traits do the work:

| Trait | Derived as | Meaning |
|---|---|---|
| `mobile` | all fields are `mobile` or owned | can be moved into a task |
| `shareable` | all fields are immutable, `Atomic`, or `Mutex` | can be read from many tasks |

- **C-10.** Both are structural and derived; there is no user-written `Send`/
  `Sync` impl in safe code. `unsafe impl shareable` exists for FFI types with
  documented external synchronisation, and every such impl is printed by
  `morrow audit --unsafe`.
- **C-11.** `Rc<T>` is not `shareable` and cannot cross a task boundary (the
  error suggests `Shared<T>`). `Cell<T>` is not shareable (suggests `Mutex`).
  These are the two most common first errors in concurrent Morrow, and both
  have a single obvious fix in the diagnostic.

### Channels and messages

```morrow
let (tx, rx) = Channel<Message>.bounded(64)
spawn { for msg in rx { handle(msg) } }
tx.send(Message.Stop)?          // suspends when full
```

- `Channel<T>` is MPMC; `bounded(n)` applies backpressure; `unbounded()` is
  available and linted in server code.
- `send`/`recv` suspend; `trySend`/`tryRecv` do not.
- Channels are `shareable` when `T: mobile`. They are the recommended way to
  move data between tasks when ownership transfer is not enough.
- `select { }` chooses among channel operations and task completions, with
  unbiased random selection in `app` and a documented fixed order in
  `--deterministic`.

### Shared state, when you really need it

```morrow
let stats = Shared.new(Stats { requests: Atomic(0), errors: Atomic(0) })
scope {
    for _ in 0..<workers { spawn { work(stats) } }
}
```

`Atomic` has the C++ memory-ordering model in its API (`Relaxed`, `Acquire`,
`Release`, `AcqRel`, `SeqCst`) with a lint that flags `SeqCst` used where a
weaker order suffices. Locks are `Mutex<T>`; `RwLock<T>` exists; there is no
`unsafe` lock-free collection in std — those are official packages with their
own audit stories.

## 6.6 How concurrency interacts with memory

| Question | Answer |
|---|---|
| Does the GC stop the world? | `app` profile: concurrent collection with short stop-the-world safepoints at suspension points and allocations; no collector at all elsewhere |
| Can a task hold an `Rc` across a task boundary? | No; `Rc` is not `shareable` (C-11) |
| Can an arena cross threads? | Not `Region`; `SyncRegion` yes, with its own atomic bump allocation |
| Do views across a suspension point work? | Yes. The borrow checker treats a suspension as an ordinary call: a `&T` held across it keeps `T` frozen. In stackful tasks the view stays on the task stack |
| Is `Mutex` poisoned by panic? | Yes, and the error is explicit ([04 §4.5](04-errors.md#45-panic-bugs-not-failures)) |
| Are destructors run on cancellation? | Yes, deterministically (C-3) |

## 6.7 Determinism

A concurrent program is usually non-deterministic, and that is a debugging
nightmare. Morrow lets a build demand determinism:

```toml
[security]
deterministic = true
```

or `morrow test --deterministic --seed=42`.

Under determinism the compiler and runtime enforce:

1. **Single-threaded cooperative scheduling** with a seeded choice function at
   every scheduling point. Task interleavings are reproducible.
2. **Ordered containers**: `Map`/`Set` iterate in insertion order; hashing is
   seeded from the program seed (and documented), so iteration is stable.
3. **No unseeded randomness**: `Rng` must be constructed from the seed.
4. **No wall-clock reads**: `Clock.now()` requires the `Clock` capability, which
   is replaced by a logical clock; using the real one is a compile error in
   deterministic mode.
5. **No real threads**: `Threads.spawn` is unavailable; `spawn` still works
   (as tasks).
6. **No `is`/pointer-address-dependent behaviour**: `ptrEq` is allowed (it is
   deterministic within a run), `address()` is not.
7. **Floating point**: operations are deterministic for a fixed target and
   optimisation level; across targets, the standard library uses strict IEEE
   semantics unless `--fast-math` is requested ([16 §16.6](16-performance.md#166-floating-point-and-reproducibility)).

Consequences: a failing test can be replayed exactly; a race is still impossible
(C-9); and the deterministic build is slower (single-threaded) and rejects some
programs. That is a deliberate trade: determinism is a **testing and
verification profile**, not a production one.

## 6.8 Why not actors, or async/await, as the model?

| Model | Strength | Cost as the *only* model |
|---|---|---|
| Async/await | zero-cost futures, explicit points | function colouring; two library ecosystems; beginners learn `await` early |
| Actors | isolation, distribution-friendly | message-passing ceremony for a loop over a list; no shared-memory performance; a framework, not a language feature |
| Threads + locks | direct, familiar | data races |
| Data parallelism only | safe and simple | cannot express a server's concurrent connections |
| **Tasks + scopes + uniqueness (chosen)** | one model for both; no colouring; race-free by the same rule as memory | stack per task; blocking calls need a pool; no manual poll control |

Actors and message passing are **libraries** (`std.actor`, official packages),
not language features. Reactive streams are a library. The language provides
tasks, channels, `select`, atomics and locks; everything else composes.

## 6.9 GPU execution (design sketch, v2)

```morrow
@kernel
fn add(a: &DeviceBuffer<f32>, b: &DeviceBuffer<f32>, out: mut DeviceBuffer<f32>) {
    let i = kernel.index()
    out[i] = a[i] + b[i]
}

let out = gpu.launch(grid: 64, block: 256) { |i| add(&a, &b, &out) }
```

- A `@kernel` function is compiled for the device target. It may use only:
  arithmetic, `Vector<T, N>`, shared memory, `Ptr` (unsafe), atomics, and
  `DeviceBuffer` indexing. No allocation, no recursion, no `dyn`, no errors, no
  `Text` formatting.
- Device buffers live in a `Device` region; transfers are explicit
  (`toDevice`, `toHost`, `map`) so the cost is never hidden.
- A host function containing `gpu.launch` must hold the `Gpu` capability.
- **Unresolved:** the exact memory model for device-side atomics, the subset's
  effect checking, and whether kernels use the same borrow checker or a
  restricted one. v1 ships no GPU support; the syntax is reserved so libraries
  and tooling can plan.

## 6.10 Summary of guarantees

| Guarantee | Safe code | How |
|---|---|---|
| No data races | **guaranteed** | C-9 |
| No lost tasks at shutdown | **guaranteed** | C-1, C-3 |
| Deterministic cleanup | **guaranteed** | cleanup ladder |
| No deadlock | **not guaranteed** | `Mutex` can deadlock; `withDeadline` mitigates |
| Deterministic execution | opt-in | §6.7 |
| Fair scheduling | **not guaranteed** | work stealing is throughput-oriented |
| Real-time deadlines | profile `realtime` only, partially | see [22 §22.5](22-limitations.md#225-hard-real-time-guarantees) |
| No starvation | **not guaranteed** | priority inversion is possible; documented |
