# 03 — Memory and regions

Status: **normative design, not fully implemented**. Regions, lifetime labels and
the borrow checker below describe the target model. The reference compiler
implements views as parameter modes: `view T` rejects writes through the
parameter, `mut T` permits them and writes back, and a read view cannot be
passed where a write view is required. It does not yet check regions, lifetime
labels or escape. Copy-on-write is also a design target: the interpreter copies
values eagerly, which keeps the same value semantics at O(n) instead of O(1).
`for item in items` binds immutable copies, and `for mut item in items` writes
each element back; both are implemented. This chapter says so where it matters.

**Implementation note (v0.3).** The four execution models do not change this
picture. The interpreter and the VM copy eagerly. The native tier covers only
scalar values and allocates text for the process lifetime; it has no collector
and no views. No model implements GC, regions, `Rc`/`Shared` or a full borrow
checker. Treat every sentence in this chapter marked "design" or "design target"
as a goal, not a description of the toolchain; `IMPLEMENTATION_STATUS.md` is the
authoritative matrix.

## 3.1 The single abstraction: regions

Morrow has **one** memory abstraction. Every allocation belongs to a **region**.

A region is:

1. a **scope of validity** — code outside it may not use its values;
2. a **policy** — how its storage is reclaimed;
3. a **name** — usable in types to relate view lifetimes;
4. a **value** — a handle you can pass to a constructor to allocate into it.

Four roles, one concept. That is why arenas, borrows, the GC heap and foreign
memory do not need separate mental models.

```morrow
fn summarize(text: view Text) -> Summary {
    region scratch {                                  // arena: freed at '}' 
        let words = text.split(' ').collect(List.in(scratch))
        let counts = count(words)                     // List lives in scratch
        return Summary.from(counts)                    // copies what escapes
    }
}
```

`scratch` above is both a value (passed to `List.in`) and the region label
`'scratch` that the checker uses. A function that returns arena-allocated data
cannot compile: the region dies at `}` and the checker says so, naming the
allocation and the return.

### Region kinds and policies

| Kind | Lifetime | Reclamation | Allocation | Where |
|---|---|---|---|---|
| **Frame** | one call frame | stack pop | bump | every function |
| **Arena** | lexical block or explicit scope | free all at scope exit | bump | `region name { }` |
| **Refcount** | last owner | immediate, deterministic | allocator | `Rc`, `Box` |
| **Runtime heap** | unreachable | tracing GC (profile `app`) | allocator | `Shared`, default heap |
| **Static** | program | never | linker | `static`, `const` |
| **Foreign** | outside Morrow | foreign code | foreign | FFI only |

**M-1.** A region's policy is fixed at its creation and never changes. Values do
not migrate between regions. There is no "promote to the heap when it escapes":
escape analysis may move an allocation from heap to stack or into a caller's
region as an optimisation, but only when the observable behaviour is identical,
and `--explain=allocations` reports where values actually went.

## 3.2 Values, places and ownership

- A **value** is typed data. Every value has exactly one **owner**.
- A **place** is storage: a local, a field, an element, the target of a view.
- A value is **copyable** if its type implements `Copy`: primitives, tuples and
  arrays of copyable types, `view T`, `fn` pointers, and product types whose fields
  are all `Copy`. Copying a copyable value duplicates it; the original stays
  valid.
- Every other value is **affine**: it may be moved once. A moved place is
  invalid; using it is an error `M1001 use of moved value`, with the move
  location and the use location shown.

```morrow
let a = [1, 2, 3]
let b = a            // value copy; both are valid
b.push(4)            // b changes, a does not

let f = File.open("data.txt")?
let g = f            // MOVE: File is affine
// f.read(1)         // error M1001: `f` was moved into `g` here
```

The target design makes the first copy O(1) with copy-on-write. The reference
interpreter copies eagerly, so the copy is O(n); the observable value semantics
are the same. See [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) and D4
in [DECISIONS.md](../DECISIONS.md).

**M-2.** `Copy` cannot be implemented by the user for a type that has a `Drop`
implementation, and `Drop` cannot be implemented for a `Copy` type. This makes
double-free structurally impossible.

**M-3.** A value with a `Drop` implementation is affine. Adding a destructor to a
type is a breaking change for downstream code that copies it; the diagnostic
says so.

## 3.3 Views

Two forms, both explicit in the type:

| Type | Name | Copyable | Mutation | Aliasing |
|---|---|---|---|---|
| `view T` | read view | yes | no (except interior-mutable fields) | any number |
| `mut T` | write view | no | yes | exactly one |

In the implemented subset a view is created by the call itself: passing a value
where the parameter says `view T` or `mut T` creates the view for the call. An
explicit ascription `let v: view List<Int> = xs`, a function returning a view and
`x.view(range)` for slices are design-only until the lifetime checker exists.

### The borrow rules

**M-4 (exclusivity).** For every place `p`, at every program point, either at
most one live write view derived from `p`, or any number of live read views
derived from `p`. Never both.

**M-5 (region order).** A view with label `'r` may be used only where `'r` is
live. `where 'a: 'b` means `'a` outlives `'b`; the compiler checks the ordering
of every region in a signature and rejects unsatisfiable ones.

**M-6 (validity).** A view's referent is not moved or dropped while the view is
live. Drop of a live-referenced value is an error, not a runtime hazard.

**M-7 (no escape).** Anonymous regions are call-scoped. A view with an anonymous
region cannot be returned, stored in a field, captured by a closure that
outlives the call, or sent to another task. This one rule removes most lifetime
annotations from application code: **if you do not write a region label, the view
cannot escape, and the compiler needs no label to check it.**

**M-8 (naming).** A view that escapes MUST carry a named region, either a
function's region parameter (`fn f<'r>(x: view Text@'r) -> view Text@'r`) or a concrete
region created by a `region` block. Names are required only where a view
genuinely outlives the call.

**M-9 (reborrow).** Passing a `mut T` to a function reborrows it for the call's
duration; the caller's place is usable again after the call returns. Two-phase
borrows handle `v.push(v.len())`: the receiver's write view is not held during
evaluation of the arguments.

**M-10 (freeze).** While a read view derived from `p` is live, `p` cannot be
mutated through any path the checker can see. Paths it cannot see must be
synchronised types (see M-12), so the rule is total in safe code.

**M-11 (interior mutability).** `Cell<T>`, `Mutex<T>`, `Atomic<T>` and `Once<T>`
may be mutated through a read view. They are the *only* types allowed to do so.
Their internal discipline (`Mutex` locks, `Cell` checks uniqueness at run time,
`Atomic` is atomic) preserves safety; their cost is visible in the type.

**M-12 (temporaries).** A temporary lives to the end of its enclosing statement.
`let name = user.name()` where `name()` returns `view Text` is an error if the
temporary user is dropped at the semicolon; the fix-it extends the binding:
`let user = ...; let name = user.name()`.

**M-13 (no self-reference).** A value cannot contain a view into itself. A
self-referential type is written with `Shared`/`Rc`, with indices, or with an
arena ([03 §3.7](#patterns)). This is a real restriction; see
[22](22-limitations.md#227-self-reference-and-graph-mutation).

**M-14 (drop order).** At scope exit, the compiler runs, in last-in-first-out
order, every `defer` executed in that scope and the destructor of every local
that is still owned, in reverse order of establishment. Fields drop in reverse
declaration order. Panics, `throw`, `return` and cancellation all run the same
sequence (the "cleanup ladder"), because errors in Morrow are *propagated
failure signals*, not unwinding ([04](04-errors.md)).

### Iteration and mutation

`for item in items` binds an immutable **copy** of each element. Writing to the
loop binding is an error (`cannot assign through an immutable binding`), so a
statement such as `for item in items { item.value += 1 }` cannot silently look
like a mutation. To change an element, use `for mut` (implemented for `List` and
fixed arrays) or assign through its place:

```morrow
for mut item in items {
    item.value += 1
}

for index in 0..items.len() {
    items[index].value += 1
}
```

`for mut item in items` needs a mutable place. The loop variable is a place, not
a live alias: after each pass, including `continue`, `break`, `return` and error
propagation, its value is written back to that element. A structural change to
the iterated collection is rejected statically (M030); a length change that
reaches the runtime panics instead of skipping or repeating an element.

Map iteration yields `(key, value)` pairs as copies and is read-only; so are
`Range` and `Text` iteration. Adding or removing elements while an immutable
`for` runs does not change the snapshot the loop is walking; a structural change
is visible only to code that runs after the loop. This is value semantics, not
iterator invalidation.

### Why `mut T` and not `&mut T`

`&mut T` is famous for confusing three ideas at once: a mutable borrow, a
mutable binding, and a reference that is exclusive but not owned. Morrow splits
them:

- `var x` — the *binding* can be reassigned.
- `mut T` — a *view* grants exclusive mutation to someone else's place.
- `T` — ownership.

In a signature, `fn push(self: mut List<T>, item: T)` reads as "push gets
exclusive access to the list and takes the item". In Rust the same signature
would be `fn push(&mut self, item: T)`, where `&mut self` is neither a variable
nor ownership. The Morrow form makes the error message "cannot borrow `items` as
write because it is borrowed as read in `len`" name the same word the
programmer typed.

## 3.4 Copy-on-write and value semantics

In the target design, `Text`, `List`, `Map` and `Set` are **copy-on-write**:
their handle has a reference count, copying is O(1), and mutation checks the
count. The reference interpreter copies eagerly (see the gap note below).

- Count == 1: mutate in place, no copy. This is the common case and the
  compiler makes it commoner with uniqueness analysis (`M-15`).
- Count > 1: copy the buffer, then mutate. The copy is O(n), visible in the
  type system only as "this was shared".

**M-15 (design-only).** Uniqueness analysis: a local that was never copied is
statically unique; `List.in(arena)` is unique by construction; a value passed as
`mut T` is unique for the duration. In all three cases the runtime check is
elided. The interpreter does not implement it.

**M-16.** Refcount atomicity is a **static property of the type**: a type's
counts are atomic exactly when the type is `shareable` (M-22), which is known
before code generation. A `Text` or a `List<Int>` therefore always uses atomic
counts, and a type that contains `Rc`/`Cell` (not shareable) uses non-atomic
counts and cannot cross a task. A value never changes atomicity at run time;
`--explain=cost` prints which counts are atomic and why.

The trade-off is explicit: value semantics eliminate aliasing bugs and make
beginners' mental model ("this is a value, it behaves like a value") correct,
at the cost of one branch per mutation and an O(n) copy at the first write after
sharing. Rust's move-only containers avoid the branch but force the programmer
to think about ownership at every call. Morrow chooses the beginner-correct
default and gives `mut T`, `move`, arenas, and `Box` to remove the cost where it
matters ([18](18-progressive.md) measures the difference in code, not in
nanoseconds).

**Implementation gap.** The reference interpreter has no copy-on-write storage
and no uniqueness analysis (`M-15`); assignment and argument passing deep-copy
containers. The design above is the target, not a claim about today's runtime.
The interpreter's observable behaviour is still value semantics, and the
checker's copy rules follow it.

## 3.5 Regions in practice

### The default region

**M-17.** Every function has a **default region** chosen by the profile:

| Profile | Default region for `List.new()` etc. | Reclamation |
|---|---|---|
| `app`, `script` | runtime heap | GC |
| `system` | frame region if it does not escape, else `Rc` | escape analysis + refcount |
| `embedded`, `core` | frame region only | compile error on escape |
| `realtime` | frame region only; heap use is an `alloc` effect error | — |

This is the whole "same code, different runtime" story in one table. The
programmer writes `List.new()`; the profile decides where the memory comes from;
`--explain=allocations` shows the answer, and a profile change either compiles
or reports the exact call that cannot be satisfied.

### Named arenas

```morrow
fn process(request: view Request) -> Response {
    region scratch {
        var headers = List<Header>.in(scratch)
        headers.push(parseHeaders(request)?)
        let body = decode(request.body, scratch)     // bytes in 'scratch
        return build(headers, body)                  // copies the response out
    }
}
```

- `region name { }` creates an arena. `name` is a value of type `Region` and a
  label `'name`.
- `.in(region)` constructs a container in that region. The result has type
  `List<T>@'name`.
- `Region` is `Copy` and **not** `Shareable`: copying a handle is harmless,
  sending one to another task is not. The handle is not ownership; the label is
  what enforces the lifetime, so `.in(scratch)` takes the handle by value.
  `SyncRegion` is the atomic arena for cross-thread bulk work (one lock-free bump
  pointer per thread, freed once at the end).
- Arena **data** cannot escape the block: the type `List<T>@'scratch` cannot be
  named outside `'scratch`, so returning one is `M-7` with a clear message and a
  fix-it that suggests `.cloneOwned()` (deep copy into the caller's region). A
  `Copy` handle cannot be used to smuggle the label out either.
- **No destructors in arenas.** `List<File>.in(scratch)` is an error: the arena
  frees memory, not resources. Store handles outside the arena, or use `Rc`.

### Passing a region

```morrow
fn parse<'r>(text: view Text, into: Region@'r) -> Ast@'r { ... }
```

This is the advanced form. It lets a caller own the lifetime of everything a
callee allocates, which is how a request-scoped server or a frame-scoped game
loop avoids per-object frees. The type says exactly where the memory comes from
and how long it lives.

## 3.6 Drop, `defer`, and resource safety

```morrow
fn readAll(path: view Text) -> List<u8> throws IOError {
    let file = File.open(path)?       // File is affine
    defer file.close()                // runs on return, throw, panic, cancel
    let size = file.size()?
    return file.read(size)?
}
```

- `Drop` is a trait: `extend File : Drop { fn drop(self: mut File) { self.close() } }`.
- `defer` is for one-off cleanup; `Drop` is for types. Both run on every exit
  path, including cancellation and panic unwinding (when the profile unwinds).
- **M-18.** `drop` runs exactly once per value, deterministically, in the order
  of M-14. There are **no finalizers** in Morrow; the GC never runs user code.
- **M-19.** A `Drop` implementation MUST NOT throw. `drop` returns `Unit` and has
  no `throws` clause. Cleanup that can fail returns a `Result` that the caller
  handles *before* dropping, or logs the failure through a capability the type
  holds. This is a hard rule; it removes the double-fault problem entirely.
- **M-20.** Destructors of values in an arena are not run (there are none); this
  is enforced by the "no resources in arenas" rule, not by discipline.

## 3.7 Sharing: four handles, four costs

| Handle | Reclamation | Thread-safe | Destructors | Use when |
|---|---|---|---|---|
| `Box<T>` | deterministic, on drop | if `T` is | yes | one owner, heap allocation |
| `Rc<T>` | refcount, last drop | no | yes | shared immutable data, single thread |
| `Shared<T>` | tracing GC | yes, if `T: Shareable` | **no** | cyclic graphs, long-lived caches |
| `Cell<T>` | owner | no | yes | one thread, checked exclusivity |
| `Mutex<T>` / `RwLock<T>` | owner | yes | yes | cross-thread mutation |
| `Atomic<T>` | owner | yes | no | counters, flags, lock-free |

```morrow
let node = Shared.new(Node { value: 1, next: .None })
node.next = .Some(Shared.new(Node { value: 2, next: .None }))
```

### The GC rule

**M-21.** `Shared<T>` requires `T: NoObservableDrop`. A type has an *observable*
drop if it, or any field, or any type parameter, has a `Drop` implementation
whose effect is visible (closing a file, releasing a lock, freeing foreign
memory). Pure memory release is not observable and is allowed.

Consequences, all of them intentional:

- The collector never runs user code. There are no finalizers, no resurrection,
  no "GC thread called my mutex while I held it".
- A resource cannot be hidden inside a garbage-collected cycle. `Shared<File>`
  is a compile error with a fix-it: use `Rc<File>` (and break the cycle
  manually) or keep the `File` outside the graph.
- Cycles of pure data (trees that point to parents, graphs, caches) are
  collected normally.

**M-22.** `Shared<T>` requires `T: Shareable` when `T` crosses a task boundary.
`Shareable` is derived structurally: a type is shareable if every field is
shareable, i.e. immutable, atomic, or a synchronised handle. There is no manual
`unsafe impl` except behind `unsafe` with a documented argument, and the audit
tool lists every one.

### When the borrow checker is in the way

Morrow gives exactly three escapes, in increasing cost:

1. **Split the borrow.** `list.view(a..b)` and `list.viewMut(c..d)` produce
   disjoint views checked by the borrow checker (`M-23`: a range view is a view
   of the elements, not the container, so two disjoint element views coexist).
   `M-26` extends this across task boundaries.
2. **Use an index or an ID.** Store `usize`/`NodeId` instead of `view Node`. This is
   the standard fix for graphs and is what data-oriented code does anyway.
3. **Use a checked shared cell.** `Cell<T>` (single-thread, runtime-checked) or
   `Mutex<T>` (cross-thread). The check is a cost you can see; the type is the
   documentation.

There is no fourth escape in safe code, and no `Rc<RefCell<...>>` culture: the
types say what they cost.

**M-26 (disjoint range views).** For a list or array `p`, two range views
`p.viewMut(a..b)` and `p.viewMut(c..d)` are disjoint when `b <= c` or `d <= a`.
The checker proves this from constants or affine loop bounds, not from arbitrary
arithmetic. A proven-disjoint write view may be **moved into a child task**
([06 C-9](06-concurrency.md#65-data-race-freedom)), because it cannot alias any
other live view. This is the whole mechanism behind `par.map` and
`par.forEach`; there is no hidden `unsafe` in the parallel library, and the rule
is available to user code as `list.splitMut(n) -> List<mut List<T>>` in `std`
(design-only, not implemented).

**M-27 (representation is not observable).** Whether a container's buffer sits
on the stack, in an arena, or on the runtime heap is an *optimisation* within the
policy chosen by its region (M-1, M-17); safe code cannot observe an address, so
moving an allocation between those places cannot change behaviour. The exception
is an explicit allocator or region annotation (`List<u8>@'scratch`,
`List.in(arena)`), which is part of the type and is checked. Refcount atomicity
follows the same rule: a type's counts are atomic exactly when the type is
`shareable` (a static property), so a value never changes atomicity at run time.

## 3.8 `unsafe`

```morrow
/// Reads the device ID register. Requires a mapped MMIO region.
unsafe fn deviceId(mmio: Ptr<u8>) -> u32 {
    // SAFETY: the caller guarantees `mmio` points at a 64-byte mapped block.
    return Ptr.readU32(mmio.offset(0x10))
}
```

Unsafe operations, exhaustively (`M-24`):

1. Reading or writing through `Ptr<T>` / `MutPtr<T>`.
2. Calling an `unsafe fn`.
3. Reading a field of a `union`.
4. `reinterpret(a)` (bit reinterpretation; the target type comes from context, and a size check is mandatory).
5. Implementing an `unsafe trait` (`Shareable`, `NoObservableDrop`, `Allocator`).
6. Creating a `Ptr` from an integer address (`Ptr.fromAddress`) — provenance is
   then unknown.
7. Accessing `MaybeUninit<T>` contents.
8. Declaring a `@layout(c)` type that violates C layout constraints.

Everything else is safe. `unsafe` is a capability ([07](07-effects.md)) and an
effect: it can be forbidden by a profile, and `morrow audit --unsafe` prints
every block with its safety comment, its author and its callers.

**Pointer model.** Pointers carry provenance ("this pointer may access this
allocation"). `Ptr.address()` and `Ptr.fromAddress()` are the only ways to
launder it, both explicit. Debug builds can run `--verify=aliasing`, a
tree-borrows-style dynamic check that aborts on a violation, so unsafe code can
be tested rather than argued about.

## 3.9 Guarantees, and where they stop

| Property | Safe code | `unsafe` code | Foreign code |
|---|---|---|---|
| No use-after-free | **guaranteed** | author's obligation | outside the model |
| No double free | **guaranteed** | author's obligation | outside |
| No dangling views | **guaranteed** | author's obligation | views of foreign memory are `unsafe` |
| No out-of-bounds access | **guaranteed** (checked or proved) | author's obligation | outside |
| No uninitialised reads | **guaranteed** | author's obligation | outside |
| No data races | **guaranteed** | author's obligation | outside |
| No integer overflow | panics (or explicit wrapping) | same | N/A |
| Allocation failure | aborts in `app`; `Result` in `system`/`embedded` | same | foreign error codes |
| No stack overflow | **not guaranteed** — aborts | not guaranteed | not guaranteed |
| No deadlock | **not guaranteed** — `Mutex` can deadlock | same | same |
| Termination | **not guaranteed** | not guaranteed | not guaranteed |
| Resource release on kill -9 | **not guaranteed** | same | same |

The honest summary: **memory safety and data-race freedom are guaranteed in safe
code, and nothing else is.** Deadlock, stack overflow, infinite loops, and
process death are outside the type system. Chapter 22 says more.

**M-25.** A `@safe` FFI wrapper is a promise by its author, not a compiler
guarantee. `morrow audit --trust` lists every such promise in the dependency
graph, because a supply-chain review needs to know which crates contain
`unsafe`.

## 3.10 Patterns that matter

| Problem | Idiom | Region cost |
|---|---|---|
| Tree with parent pointers | `Shared<Node>` or indices into a `List` | GC, or none with indices |
| Parser producing many small nodes | `region scratch { }` + `Ast@'scratch` | one bump pointer, one free |
| Large buffer reused per frame | `Buffer` in a `Frame` struct passed as `mut` | zero allocation in steady state |
| Read-only config shared by threads | `Shared<Config>` where `Config: Shareable` | GC once, no locks |
| Cache with eviction | `Rc<Entry>` in a `Map` | refcount, deterministic |
| Zero-copy network parse | `view [u8]` view over the receive buffer | zero copies |
| FFI object ownership | `Foreign<T>` handle with a `free` function | explicit |
| Fixed-size packet | `[u8; 1500]` on the stack | zero |

## 3.11 Unresolved

1. **Region inference quality.** Whether anonymous call-scoped regions cover
   enough real code to keep annotation rates under 5% ([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)).
   The prototype must measure this; a fallback is to allow `'static`-like
   inferred escape regions.
2. **`Cell<T>` fallback ergonomics.** A checked borrow at runtime needs a good
   error message when it fails. Design sketch only.
3. **Arena-aware `Drop`.** Not supported by design (M-20). If real code needs
   resources in arenas, a `Region.withCleanup` list would be the smallest fix.
4. **GC pause targets.** Sub-millisecond incremental steps are the design goal,
   not a measurement; no implementation exists yet.
