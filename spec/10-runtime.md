# 10 — Runtime architecture

Status: **normative** for the component model and the GC rule; **design goal**
for pause times, which cannot be measured before an implementation exists.

**Implementation note (v0.3).** The reference toolchain has one runtime, shared
by the interpreter, the VM and fused executables: owned values, eager copies,
typed failure signals, no collector and no scheduler. Its safety rails are 50
million evaluation steps, 512 nested calls and ten-million-element ranges.
Native executables carry a small generated runtime for text, checked integers
and printing, with process-lifetime text allocation and no GC. The component
menu, profiles and collector design below remain targets; there is no
`morrow build --profile` yet and no runtime component selection.

## 10.1 The runtime is a menu

A Morrow program links only the runtime components its effects require. This is
not linker magic: the runtime is a set of crates, each exposing a single
initialisation entry, and the compiler computes the required set from the
program's inferred effects and its profile.

| Component | Needed when | Contains |
|---|---|---|
| `rt-core` | always (even `core`) | panic handler stub, memcpy/memset, entry glue |
| `rt-alloc` | `alloc` effect or any heap type | allocator, `GlobalAlloc` impls, OOM handling |
| `rt-drop` | any `Drop` in the program | cleanup glue for unwinding profiles |
| `rt-sched` | `suspend` or `spawn` | M:N scheduler, stacks, work stealing, blocking pool |
| `rt-gc` | `Shared<T>` in the program | collector, write barriers, safepoints |
| `rt-backtrace` | `--backtrace=on` | symbolisation |
| `rt-dyn` | `Dyn` capability used | loader, plugin ABI shims |
| `rt-gpu` | `Gpu` capability used | device management (official package) |

**R-1.** The build asserts the component set. `morrow inspect --symbols` fails CI
if a program with no `suspend` contains scheduler symbols. This is how "no hidden
runtime" is a checked property rather than a claim.

**R-2.** No global constructors. A `static` is either a `const`-initialised value
or a `Once`/`Atomic` initialised lazily. Startup runs: stack setup, allocator
setup (if present), capability grant check, `main`, exit. Nothing else.

**R-3.** Startup time is a design target: under 1 ms to the first line of `main`
for a static binary, excluding dynamic loader costs. There are no measurements
yet; the mechanism is "no constructors, no reflection scan, no class loading",
and that is checkable by inspecting the symbol table.

## 10.2 Memory: allocators and regions

```morrow
pub trait Allocator {
    unsafe fn allocate(self: &Self, layout: Layout) -> Option<NonNull<u8>>
    unsafe fn deallocate(self: &Self, ptr: NonNull<u8>, layout: Layout)
    fn available(self: &Self) -> Option<usize> { .None }
}
```

| Allocator | Used by | Notes |
|---|---|---|
| `SystemAlloc` | default in `system`/`app` | `malloc`/`mmap`; large allocations are page-backed |
| `StaticAlloc` | `embedded` | a fixed arena declared at link time; OOM is `Result` |
| `ArenaAlloc` | `region` blocks | bump pointer, bulk free, no individual free |
| `PoolAlloc<T>` | object pools | fixed-size slots, O(1) free list |
| `TrackingAlloc` | debug builds | leaks, double-frees, allocation sites |

- Allocators are values, passed like any other capability. `List<T>.in(region)`
  is the surface syntax; the type system tracks the region.
- **R-4.** Allocation failure: with `SystemAlloc`, OOM aborts with a message and
  the allocation site (the only sane behaviour for a program that cannot make
  progress); with `StaticAlloc` and arena allocation in `embedded`/`system`,
  fallible APIs (`tryPush`, `tryReserve`) return `OutOfMemory` and infallible
  APIs abort. The standard library documents which is which on every method.
- **R-5.** Zero-sized allocations are legal and return a dangling aligned
  pointer; `Layout` validates alignment (power of two) at compile time when
  constant.

## 10.3 The garbage collector

Used only in `app` and `script`. Design constraints, in priority order:

1. **Views into GC objects must stay valid** (M-6), therefore the collector is
   **non-moving** for objects that can be referenced by a view. This is the
   single most important constraint and it rules out copying collectors.
2. **No user code during collection** (M-21): no finalizers, no weak callbacks
   that run code, no resurrection.
3. **Short pauses**, because the profile is used for interactive applications.
4. **Thread scalability**: allocation must not take a global lock.

### Design

| Aspect | Choice | Why |
|---|---|---|
| Algorithm | concurrent mark-sweep, non-moving | views; simple to verify; cycles collected naturally |
| Allocation | per-thread bump region → size-class free lists | fast path is a pointer bump |
| Large objects | separate page-backed space | avoid fragmentation of small classes |
| Marking | concurrent, tri-colour with incremental update barrier | short pauses |
| Roots | stacks (safepoints), statics, registers | precise, no conservative scanning |
| Pauses | only for root snapshot handshakes at safepoints | bounded by thread count, not heap size |
| Compaction | none by default; opt-in `--gc-compact` at quiescent points | moving breaks views |
| Weak refs | `WeakShared<T>` with "cleared after collection" semantics | no user code |
| Interior pointers | supported (views point into objects) | required by the language |
| Fragmentation | accepted; size classes + large object space mitigate | the price of non-moving |

**R-6.** Safepoints are exactly the suspension points plus allocation call sites
plus loop back-edges in functions that allocate. The compiler emits them; the
collector's handshake is a counter check (one load, one predictable branch).

**R-7.** Write barriers are emitted only for stores into `Shared`-reachable
objects, and only when the field type can contain a `Shared`. `--explain=barriers`
lists them. In a program with no `Shared`, no barrier is emitted.

**R-8.** Cross-thread collection uses a snapshot-at-the-beginning mark with a
deletion barrier, so a mutator never needs to stop for longer than a handshake.
The exact barrier (Dijkstra vs Yuasa) is an implementation choice; the
*observable* contract is: no dangling views, no user code during collection, and
a documented maximum pause target of 1 ms at the 99.9th percentile on the
reference machine (a design target, to be measured).

**R-9.** A `Shared` allocation that the program drops is collected; there is no
explicit free for `Shared` (that is `Rc`). Mixing the two is a type error, not a
runtime hazard.

## 10.4 Tasks and stacks

- **Stack size.** 2 KiB initial, growable by adding stack segments (not
  reallocating, because views into the old stack must stay valid). Maximum
  default 1 MiB per task, configurable per scope: `scope(stack: 64KiB)`.
- **Stack switch.** Callee-saved registers + stack pointer + a small header.
  Suspension is a function call into the scheduler; resume is a return.
- **Work stealing** as in [06 §6.3](06-concurrency.md#63-the-scheduler).
- **Blocking pool.** Separate threads, sized `min(64, cores * 4)` by default,
  with a queue. `block` calls from tasks go there; `block` calls from OS threads
  block in place.
- **Cancellation** sets a flag on the task; `Suspend` terminators check it and
  take the cancel edge. No asynchronous signals, no thread interruption.
- **No runtime scheduler in `system`/`embedded`**: `spawn` is a compile error
  (profile forbids `suspend`), and threads are the platform's threads.

## 10.5 Panic and unwind

| Profile | Panic behaviour |
|---|---|
| `app` | unwind the task, run cleanup ladder, then abort the process if uncaught at the task root |
| `system` | unwind only if the binary links the unwinder (`--panic=unwind`), else abort |
| `embedded`, `core` | abort, with inlined destructors for the current frame |
| `realtime` | the `panic` effect is forbidden; checks are compiled out with proofs or explicit `unreachable` |

**R-10.** The unwinder uses Itanium-style tables generated from MIR (not DWARF
CFI alone), so cleanup is precise and does not depend on frame pointers.
`--panic=abort` removes the tables and the component.

**R-11.** `Recover` capability gates catching a panic. Without it, `catch panic`
does not exist; with it, the API is `Recover.run(|| ...) -> Result<T, PanicInfo>`
and it is listed in the audit.

## 10.6 Reflection and dynamic loading

- **No runtime reflection by default.** Type names are not in the binary unless
  `@reflect` is applied to a type; then a compact metadata table is emitted
  (name, kind, fields, size, align) and `TypeInfo.of(value)` returns the entry for
  that value's type.
- `Any` uses a 64-bit type id and a vtable-free cast (the value carries its id);
  no metadata table is needed for casting to a concrete type, because the cast is
  checked against the id and the target layout is known statically.
- **Plugins** load through the `Dyn` capability and the `morrow-abi` C ABI
  ([11 §11.6](11-ffi.md#116-plugin-abi)). The host grants a capability set per
  plugin; the ABI has a version and a function table, and a version mismatch is
  reported before any plugin code runs.
- **Dynamic loading is not used for generics, traits, or "hot reload".** Hot
  reload is a library feature built on plugins, with explicit state transfer.

## 10.7 Embeds and hosts

The embedding API makes Morrow a guest in another process:

```morrow
// Host side, Rust/C ABI.
let rt = Runtime.new(RuntimeConfig {
    profile: Profile.Script,
    heap_limit: Memory.mebibytes(64),
    capabilities: CapSet.deny_all().grant(Fs.restrict("./plugins")),
})?
let module = rt.load("plugin.morrowc")?
let result: Any = rt.call(module, "process", [request.into()])?
```

- **R-12.** A host can cap heap, stack, task count and CPU time per call. A
  plugin cannot exceed its capability set, and `rt.call` catches panics at the
  boundary (`Recover`).
- The guest has no access to the host's memory except through the ABI's
  `Foreign<T>` handles, which carry an owner and a drop function.
- This is the supported route for Python, JVM, .NET and JavaScript integration:
  the host owns the runtime, Morrow owns the module. It is not transparent
  interop, and the specification says so.

## 10.8 Binary size and startup

Mechanisms, not numbers:

- No runtime metadata unless `@reflect`.
- No unwinder unless `--panic=unwind`.
- No GC unless `Shared` is used.
- No scheduler unless tasks are used.
- Generic instantiation deduplication and `@noMonomorphize` for size.
- `-C link-dead-code=no`, section GC, `--opt=size` inlines less and shares
  instantiations.
- `profile embedded` with `StaticAlloc` produces a static image with a fixed
  `.data`/`.bss`; no heap at all.

**R-13.** The `hello world` binary in `profile core` on `x86_64` is specified to
contain: `_start`, a `write` syscall sequence, `exit`, and the string. CI asserts
this with a symbol allow-list. The corresponding `profile app` binary contains
the allocator and GC only if the program mentions `Shared`, which `hello world`
does not.

## 10.9 Determinism and reproducibility of the runtime

- Thread scheduling is a source of non-determinism; `--deterministic` replaces
  the scheduler with a single-threaded seeded one ([06 §6.7](06-concurrency.md#67-determinism)).
- Heap addresses are never observable in safe code (no `address()` without
  `unsafe`), so a run's output does not depend on allocation order.
- Panic messages contain no addresses unless `--backtrace=on`.
- The runtime version is part of the binary's build metadata, printed by
  `morrow inspect --version`, and the compiler refuses to mix runtime crates
  from different compiler versions (a hard error at link time).

## 10.10 Runtime summary

| Question | Answer |
|---|---|
| Is there always a runtime? | No. `profile core` has `rt-core` only: entry and a panic stub |
| Can I build without a GC? | Yes: any profile but `app`/`script`; no `Shared` allowed |
| Can I build without a scheduler? | Yes: `system`, `embedded`, `core`, `wasm` v1 |
| Can I choose the allocator? | Yes: pass it as a value; `StaticAlloc` for fixed budgets |
| Are destructors deterministic? | Yes, in every profile |
| Is there a stop-the-world pause? | Only short root handshakes in `app`; none elsewhere |
| Can a plugin escape its sandbox? | Only through `unsafe` or the ABI, both audited; OS sandbox as defence in depth |
| Is the ABI stable? | No, except `@layout(c)` and `morrow-abi` ([20 §20.5](20-evolution.md#205-abi-policy)) |
