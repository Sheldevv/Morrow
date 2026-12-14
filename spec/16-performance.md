# 16 — Performance strategy

Status: **normative** for the cost model; **unmeasured** for all numbers. No
implementation exists. Every quantitative claim in this chapter is a *design
target* with the mechanism that should achieve it, and the chapter says where
the target may fail.

## 16.1 The cost model, as a contract

Every construct belongs to one of three classes. The compiler must be able to
justify the classification, and `morrow explain --cost` reports it.

| Class | Meaning | Examples |
|---|---|---|
| **Free** | no code beyond the obvious | field access, arithmetic on machine types, `view T`/`mut T` passing, generic instantiation, `const`, zero-cost newtype, `match` on an enum (jump table), `for` over an array |
| **Bounded** | one small, predictable cost at a known position | COW check on first mutation, bounds check, vtable call, refcount increment, `?` on an error, capability path check, task spawn (allocation + schedule) |
| **Explicit** | you named it | `Box.new`, `Shared.new`, `Arena.new`, `clone`, `sort`, `json.encode`, `spawn`, `gpu.launch` |

There is no "it depends on the optimiser" class. Optimisation removes cost from
the Bounded class; it never changes the semantics or introduces a fourth kind.

## 16.2 Where the cycles go: expected overheads

These are the places Morrow is slower than hand-written C or Rust, by design,
with the mechanism that bounds each one.

| Source of overhead | Worst case | When it disappears |
|---|---|---|
| COW refcount check on container mutation | one load + branch per mutation | statically unique local, `mut T` parameter, arena container (M-15) |
| COW copy at first shared write | O(n) once | `List.withCapacity`, building in place, `mut T` |
| Refcount atomics for cross-task values | one atomic op per clone | single-thread values are non-atomic (M-16) |
| Bounds checks | one compare + branch per index | proven by loop bounds, `unsafe` after a check, iterators |
| `dyn` dispatch | one indirect call, no inlining | generic parameter, devirtualisation |
| GC write barriers | one store + branch on pointer fields | no `Shared` in the program, `alloc` arena, `profile system` |
| Task stack per `spawn` | 2 KiB + switch | `par.map` amortises; `system` profile uses OS threads only |
| Integer overflow checks | one branch per arithmetic op | `--overflow=wrap`, `.wrappingAdd` |
| Contract checks | one predicate per `requires`/`ensures` | `--check=release`, proved obligations |
| Capability path resolution | one `openat` relative to a directory fd | never (it is also safer and comparable to a normal open) |
| Error path | a return + tag | never (there is no unwinding) |

The list is the honest answer to "what does safety cost". Each item has a named
escape, and the escape is visible in source.

## 16.3 Optimisations the compiler will perform

### MIR level (before codegen)

1. **Copy propagation / const folding / DCE** on SSA-valued locals.
2. **Inlining** with a cost model; MIR is available across crates, so
   cross-package inlining works without LTO for small functions. `@inline` and
   `@noinline` are hints.
3. **COW elision (M-15).** If a container is uniquely owned at a mutation site,
   remove the refcount check and the branch. Uniqueness comes from linear
   analysis of locals, `mut T` parameters, and arena provenance.
4. **Escape analysis** for `Box`/`Rc`/`Shared` allocations that do not escape the
   function: stack-allocate or promote into the caller's region when the
   observable lifetime is unchanged. Every promotion is reported by
   `--explain=allocations`.
5. **Drop elision** for values with no observable drop.
6. **Bounds-check elimination** from loop range facts and from `if i < len`
   dominated uses. The analysis is deliberately simple: affine loop bounds and
   direct dominance, no theorem proving.
7. **Devirtualisation** of `dyn` calls whose concrete type is locally provable,
   plus a post-link pass using the whole-program vtable table.
8. **Specialisation** of generic functions for hot const arguments (`N = 3`, `4`,
   `8`) when `@specialize` is present.
9. **Task elimination** for `spawn` whose body is provably non-suspending and
   whose result is immediately joined: the task becomes a direct call.

### Backend level

- **Current native tier:** C11 through the system compiler, with `-O0` to `-Oz`.
  It has no published benchmarks; the interpreter is the semantic reference, not
  a performance target.
- **Cranelift** for dev: fast codegen, checks on, no heavy optimisation. The goal
  is a 5–10× faster edit-build-run cycle than release.
- **LLVM** for release: inlining, unrolling, vectorisation, GVN, LTO, PGO, BOLT.
  The compiler emits TBAA metadata with Morrow's aliasing information, so LLVM can
  use `noalias` on `mut T` parameters (which is sound because write views are
  exclusive).
- **SIMD.** `Vector<T, N>` types map to native vectors; `simd.map`, `simd.reduce`
  and explicit shuffle intrinsics are in `std.simd` (official package for
  platform-specific intrinsics). Autovectorisation handles the rest.
- **PGO.** `morrow build --pgo-use profile.profdata`. The instrumentation build is
  a separate profile; the merged optimisation is deterministic given the same
  profile.

## 16.4 Compile-time performance

| Lever | Mechanism |
|---|---|
| Incremental | query memoisation, red-green invalidation ([09 §9.7](09-compiler.md#97-incremental-and-parallel-compilation)) |
| Parallel | module SCCs, function bodies, codegen units |
| Low annotation re-checking | interface hashes are semantic; private body changes do not invalidate dependents |
| Fast dev codegen | Cranelift, no LLVM optimisation, checks on |
| Monomorphisation control | `@noMonomorphize`, size thresholds, CGU dedup |
| Comptime budgets | fuel, caching, `--timings` ([08 §8.9](08-comptime.md#89-compilation-time-budget)) |
| Thin LTO by default | full LTO is opt-in for release builds |

Design targets (not measurements): full check of 100k lines under 8 s on 8 cores;
incremental edit to diagnostics under 100 ms; `morrow run` of a hello-world
under 150 ms cold, under 40 ms warm.

These targets are chosen so that the edit-build-test loop is not the reason
people leave the language. If the prototype misses them by 2×, the roadmap has a
phase for it ([23](23-roadmap.md)), and the budget is a release gate.

## 16.5 Runtime performance

Structural expectations, with the reasoning, and **no numbers**:

- **Numeric kernels** should be within 10% of C/Rust when the code uses
  `mut [T]`, arrays, and no allocation in the loop. The mechanisms: no bounds
  checks after elimination, `noalias` from exclusive views, LLVM vectorisation,
  no GC barriers (no `Shared` in the loop).
- **String and JSON processing** should be competitive with Rust, because the
  representation is the same (UTF-8, length-prefixed, views) and the parser is
  zero-copy. The extra COW check on text building is the only structural cost.
- **Allocation-heavy application code** in `profile app` is a tracing-GC workload:
  it will be faster than allocation-heavy Python and slower than an arena-tuned
  Rust program. This is the price of the beginner default, and `region` is the
  documented way out.
- **Server throughput** should be competitive with Go: stackful tasks and a
  work-stealing scheduler are the same architecture, with the addition of
  per-request arenas (a Go server would allocate per request and let the GC clean
  up; a Morrow server can free the whole request arena at once).
- **Startup** should beat JVM/CLR by a wide margin (no class loading, no JIT warm
  up) and be comparable to a static Go binary; a `core`-profile binary is
  comparable to a static C binary.
- **Binary size** for a hello world in `core` should be within a few KiB of the
  equivalent C. In `app`, the GC and scheduler only link if used ([10 R-1](10-runtime.md#101-the-runtime-is-a-menu)).

## 16.6 Floating point and reproducibility

- Strict IEEE-754 by default: no reassociation, no `-ffast-math`, no x87 excess
  precision. `Float` is binary64 everywhere.
- `--fast-math` enables reassociation and is **a different programme**: it is
  recorded in the binary metadata and forbidden in `realtime` and deterministic
  builds.
- `par.reduce` has a fixed tree order, so a float reduction is reproducible for a
  fixed thread count.
- Cross-target bit-identical floats are guaranteed for basic operations
  (`+ - * / sqrt`, `fma`) on targets with IEEE semantics; transcendental
  functions (`sin`, `exp`) are provided by `std.math`'s own implementation where
  the platform's libm differs, so a result does not depend on the host libm.
  This is slower than a hand-tuned libm on some platforms, and it is a deliberate
  trade for reproducibility in scientific code.

## 16.7 Comparisons, honestly stated

| Compared with | Morrow is likely better at | Likely worse at |
|---|---|---|
| **C** | safety, error handling, generics without macros, build system, concurrency | tiny binaries, exotic targets, 40 years of libraries, compile-time certainty about layout without attributes |
| **C++** | compile times, error messages, safety, concurrency, module system | template metaprogramming expressiveness, existing code, ABI stability for plugins, zero-overhead abstractions in extreme cases |
| **Rust** | learning curve, async without colouring, arenas as a first-class safe feature, compile times (target) | raw performance in some patterns (COW, no explicit lifetimes means fewer optimisations), `no_std` maturity, ecosystem size |
| **Go** | type system, generics (real ones), performance of numeric code, error values with types | simplicity of the runtime, goroutine maturity, deployment simplicity, compile speed (Go is exceptional) |
| **Java/C#** | startup, memory footprint, no JVM dependency, systems reach, value types by default | JIT peak performance in long-running server code, library ecosystem, tooling maturity |
| **Swift/Kotlin** | cross-platform native, systems reach, no ARC/GC in `system` | mobile platform integration, UI frameworks, tooling integration |
| **Python** | everything performance-related, type safety, deployability | scripting ergonomics, library breadth, interactive data work, adoption |

Two claims are deliberately absent: "faster than Rust" and "as simple as Go".
Both are unsupported by any evidence, and one of them is probably false.

## 16.8 Performance cliffs the design accepts

1. **Shared container mutation.** A `List` cloned into ten places and mutated in
   a loop copies on every mutation while shared. The fix is `mut` or an arena;
   `--explain=cost` points at the site.
2. **`dyn` in a hot loop.** One indirect call per iteration, no inlining. The
   lint `T2011` warns.
3. **GC in a latency-sensitive service.** `profile app` has a collector; if the
   tail latency matters, use `system` + arenas. This is a profile decision, not a
   language one, and it is available.
4. **Monomorphisation bloat.** Many generic instantiations increase code size and
   instruction-cache pressure; `@noMonomorphize` and `--opt=size` trade it back.
5. **Capability checks on every filesystem call.** Mitigated by `openat`-relative
   resolution (which is also faster than canonicalising absolute paths) and by
   holding an open `File` handle for hot paths.
6. **Overflow checks.** A branch per arithmetic op in `app`. Removable per module
   or per function with `--overflow=wrap` and explicit wrapping APIs.
7. **Deep generic abstraction in numeric code.** Trait-based math may not inline
   as well as concrete code; `@specialize` and concrete fast paths in `std.math`
   are the mitigation.

## 16.9 Benchmark methodology (what will be measured, not what is claimed)

The benchmark suite is part of the repository from the prototype phase, because a
language without a benchmark culture optimises the wrong things.

| Suite | Workloads | Metric |
|---|---|---|
| `micro` | arithmetic, loops, bounds checks, dispatch, COW | cycles/op, code size |
| `app` | JSON parse/encode, HTTP request, CLI startup | wall time, peak RSS |
| `numeric` | matmul, n-body, FFT, stencil | GFLOP/s vs C baseline |
| `concurrency` | fork-join, channel ping-pong, server throughput | ops/s, p99 latency |
| `compile` | 10k, 100k, 1M lines, incremental edit | seconds, memory |
| `size` | hello world, minimal server, GUI app | bytes |
| `determinism` | the `app` suite under `--deterministic` | overhead factor |

Rules: published with hardware, compiler flags, and variance; no cherry-picking;
regressions over 3% block a release unless justified in the PR; comparisons
against C, Rust, Go, Java and Python use idiomatic code written by someone who
uses that language, and the code is in the repository for review.

Until then, this chapter contains **no benchmark numbers**, and any document that
quotes one is wrong.
