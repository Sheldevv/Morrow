# 09 — Compiler architecture

Status: **normative** for the pipeline and IR contracts; implementation choices
marked as such. This chapter is written so that a second team could build a
conforming compiler from it.

## 9.1 Design constraints

| Constraint | Number (design target) | Consequence |
|---|---|---|
| Incremental edit → diagnostics | ≤ 100 ms for a 5k-line file | Query-based architecture, no whole-program passes for the editor |
| Full check of 100k lines | ≤ 8 s, 8 cores | Module-level parallelism, no global inference |
| Release optimisation | within 10% of clang -O2 on numeric kernels (goal) | MIR optimisations + LLVM backend |
| Dev build speed | 5–10× faster than release | Cranelift backend, checks on |
| Deterministic output | bit-identical binaries for identical inputs | Sorted iteration, stable hashing, no timestamps |
| Compiler crash rate | zero on invalid input (fuzz-enforced) | No `unwrap` on user input; total functions on AST |

The last row is a requirement, not an aspiration: a compiler that crashes on
malformed code is a denial-of-service vector for every IDE and CI system.

## 9.2 The pipeline

```text
source
  │  lexer (hand-written, UTF-8, span-preserving)
  ▼
token stream ── indent transform (optional) ── statement terminators
  │  parser (recursive descent + Pratt for expressions)
  ▼
CST (lossless, formatter and refactoring friendly)
  │  lowering + name resolution (scopes, imports, visibility)
  ▼
HIR (typed in a second pass; module-level, stable node ids)
  │  type checking ─ bidirectional, per body
  │  effect inference ─ union lattice, per body
  │  contract checking ─ refinement facts
  ▼
THIR (typed HIR: every node annotated, coercion-free, view insertions explicit)
  │  lowering to control-flow graph, drop elaboration
  ▼
MIR (CFG, SSA-valued locals, region and effect annotations, cleanup ladder)
  │  borrow checking (NLL + Polonius-style regions)
  │  MIR optimisations (inline, const-prop, DCE, devirtualise, COW-elide)
  ▼
MIR (verified, monomorphisation templates)
  │  codegen per backend
  ▼
LIR (target-independent: explicit loads/stores, calls, ABI-shaped aggregates)
  │
  ├─ Cranelift  → dev object code (fast)
  ├─ LLVM IR    → optimised object code (release, PGO, LTO)
  ├─ Wasm       → .wasm module
  ├─ C          → portable bootstrap / unusual targets
  └─ bytecode   → REPL, script profile, comptime interpreter
```

**C-1.** Every stage is total on malformed input: the compiler reports an error
and stops, it does not panic. Fuzzing the parser and the type checker is a
release gate.

**C-2.** The CST is lossless (whitespace and comments preserved) because the
formatter, the LSP rename and the indentation transform all need it.

**C-3.** There is exactly one definition of every semantic rule. The checker, the
const evaluator and the comptime interpreter share the same arithmetic and
conversion functions; divergence is a bug class the test suite hunts with
differential execution (below).

## 9.3 IR contracts

### HIR

Module-level, name-resolved, with stable `NodeId`s. HIR is what the LSP uses for
hover, go-to-definition and rename; it survives edits better than MIR.

```text
HirFn  { id, name, generics, params, ret, throws, where, contracts, body, effects }
HirExpr { id, kind, ty: Option<Type>, span }
kind  = Literal | Path | Call | MethodCall | Field | Index | Block
      | If | Match | Loop | While | For | Closure | Unary | Binary
      | Assign | Return | Throw | Break | Continue | Try | Catch
      | Spawn | Scope | Region | Unsafe | Comptime | ...
```

### THIR

Every expression is fully typed; every implicit operation is an explicit node:

- `ViewInsert { from: T, to: &T | mut T }`
- `DerefView`, `Reborrow`, `Copy`, `Move`
- `CoerceToDyn { vtable: TraitId }`
- `WidenError { from: Set, to: Set }`
- `NumericLit { value, ty }`
- `Desugar` markers for `?`, `??`, `if let`, `catch`, `for`, string
  interpolation, and `defer`.

Rule: **if the surface syntax does something implicit, THIR shows it.** This is
the mechanism behind "the compiler tells you what it inserted" and behind
several diagnostics.

### MIR

A control-flow graph per function. Locals are SSA-valued at def sites but
mutable through `StorageLive`/`StorageDead` and partial-move tracking.

```text
MirFn {
  locals:     [Local { ty, kind: Arg|Temp|Local|Return, drop: Option<DropKind> }],
  blocks:     [BasicBlock { statements: [Stmt], terminator: Terminator }],
  regions:    [RegionInfo { kind, parent, order }],
  effects:    EffectSet,
  contracts:  [Obligation],
}

Stmt ::= Assign(place, Rvalue)
       | StorageLive(local) | StorageDead(local)
       | Deinit(place)                  (* partial move *)
       | FakeRead(place) | FakeWrite(place)   (* borrowck precision *)
       | Retag(place, tag)              (* aliasing model *)
       | ContractCheck(obligation, place)

Rvalue ::= Use(op) | Ref(region, mutability, place) | Binary(op, op1, op2)
         | Aggregate(kind, [op]) | Discriminant(place) | Len(place)
         | Cast(kind, op) | Repeat(op, const) | ...

Terminator ::= Goto(bb) | SwitchInt(op, [val → bb], default)
             | Call { callee, args, ret, unwind: Option<CleanupPath> }
             | Return | Throw(error_op) | Drop { place, target, unwind }
             | Assert { cond, msg, target, unwind }
             | Suspend { resume, cancel }        (* suspension point *)
             | Unreachable
```

Two design decisions matter:

1. **Errors are terminators, not unwinding.** `Throw(error_op)` transfers
   control to the function's error return; the cleanup ladder is explicit `Drop`
   edges. `unwind` exists only for panics and only in profiles that unwind.
2. **Suspension is a terminator.** `Suspend` marks the exact points where a task
   may be paused and cancelled. The scheduler, the cancellation check and the
   stackless backend (if any) all consume the same information.

### LIR

Target-independent but machine-shaped: explicit addressing modes, aggregate
passing by value or by pointer per ABI, no generics, no traits, no regions
(already lowered to lifetimes of values). LIR is where the ABI is decided, so
backends cannot disagree about struct passing.

## 9.4 Borrow checking

**C-4.** Borrow checking runs on MIR after drop elaboration, before optimisation.
The algorithm:

1. **Region inference.** Each `Ref` creates a region; unification computes
   constraints (`'a: 'b`) from uses. Anonymous regions are function-local;
   named regions come from the signature.
2. **Liveness.** Standard backward dataflow computes live locals at each point,
   refined by `FakeRead`/`FakeWrite` inserted for two-phase borrows and for
   views passed to calls.
3. **Loans.** For each `Ref`, a *loan* is created on the place, with a
   mutability. A loan is live while any view derived from it is live.
4. **Conflicts.** At each point, the loan set must satisfy M-4: no live write
   loan overlapping any other loan on the same place, and no move/drop of a place
   with a live loan. The error is constructed from the *two* loans, their
   creation spans, and their last uses — this is what produces the "borrow chain"
   diagnostic.
5. **Conditional control flow.** A Polonius-style variant handles loans that are
   live only on some paths (the `if let Some(x) = map.get(..) { map.insert(..) }`
   pattern). It is enabled by default; the cost is a more expensive fixpoint,
   bounded by the function size.
6. **Region escape.** Views whose region is the function's own region cannot
   appear in the return value or in a value stored into a longer-lived place
   (M-7). This check is syntactic on the region of the operand and does not need
   whole-program information.

**C-5.** Borrow checking is per function and never looks at another function's
body. Its only inputs are the signature (with region parameters) and the MIR.
This is the property that makes separate compilation and incremental checking
possible, and it is why elided regions must be call-scoped (M-7).

**C-6 (aliasing model).** `Retag` statements record the tree-borrows-style
permissions for each reference. In release they are no-ops; with
`--verify=aliasing` they become checks that abort on a violation. The model is
specified in [03 §3.8](03-memory.md#38-unsafe) and validated against the unsafe
code test suite.

## 9.5 Drop elaboration and the cleanup ladder

For every scope, MIR records the drop order (M-14) and generates:

- a normal path: drops on `Return`, in reverse establishment order;
- a throw path: drops between the `Throw` and the error return;
- a panic path (if the profile unwinds): the same drops, plus the panic
  resume;
- a cancel path: the same drops, then `Cancelled`.

`defer` blocks are lowered to flags plus conditional drops, so a `defer` after an
early return does not run (it was never established). This is why M-14 says
"every `defer` executed in that scope", not "every `defer` written".

**C-7.** Drop is *not* a call to user code from the unwinder in profiles without
unwinding: the drops are inlined before the abort. Safe code never depends on
unwinding to release a resource.

## 9.6 Monomorphisation and codegen

- Generic MIR is stored in the interface file as a **template** with
  placeholders.
- Instantiation happens in the consuming crate; the result is cached by
  `(generic id, type args, const args)`.
- `@noMonomorphize` on a type argument (or `--opt=size` above a size threshold)
  emits one dynamic instantiation and boxes the type arguments, converting
  monomorphisation cost into dispatch cost — the explicit trade from
  [02 T-13](02-types.md#25-generics).
- Each backend receives identical LIR, so ABI decisions cannot diverge. ABI
  conformance tests compile the same program with all backends and compare
  observable behaviour, including struct passing across FFI.

**C-8.** The bytecode interpreter is the **reference implementation of
semantics**: the conformance suite runs every test on the interpreter and on each
backend, and any divergence is a bug in the backend (the interpreter is simpler
to audit). Floating-point results are compared bitwise under strict mode.

## 9.7 Incremental and parallel compilation

- **Queries.** The compiler is a set of memoised queries (`parse(file)`,
  `resolve(module)`, `check(fn)`, `mir(fn)`, `codegen(unit)`). Each query records
  its inputs; an edit invalidates the transitive closure. The design is
  salsa-shaped: red-green marking, no manual invalidation.
- **Granularity.** Function bodies are the unit of type checking and borrow
  checking; modules are the unit of resolution; codegen units are functions
  grouped by module.
- **Parallelism.** Modules in a package are scheduled as an SCC DAG across
  workers. Within a module, function bodies check in parallel once resolution is
  done. Codegen is parallel per CGU with a deterministic merge order.
- **Caching.** Object files and MIR templates are cached content-addressed
  (`~/.cache/morrow/<hash>`), so a rebuild after `git switch` reuses everything
  that did not change.
- **Interface files.** `.morrowi` contains: public items with types, effects,
  capability parameters, region parameters, inferred return types, the MIR
  templates for generics, derive outputs and the semantic hash of every input.
  A change to a private body never invalidates a dependent; a change to an
  effect set does ([20 §20.3](20-evolution.md#203-semver-for-a-language-with-effects)).

**C-9.** The interface hash is *semantic*: it hashes the normalised types and
effects, not the source text. Reformatting or renaming a private local does not
invalidate dependents; changing `throws` does.

## 9.8 Cross-compilation and targets

```text
morrow build --target aarch64-linux-musl --profile system --release
morrow build --target thumbv7em-none-eabi --profile embedded
morrow build --target wasm32-unknown --profile wasm
```

A target is a declarative record: architecture, OS, ABI, pointer width,
endianness, available atomics, unwinding support, default allocator, and the
set of profiles it supports. There are no `cfg` flags invented by users; the
record is the whole truth and it is printed by `morrow target list`.

- **Sysroot.** Each target has a sysroot with `core`, `alloc` (if available) and
  `std` (if available) built for that profile.
- **Linker.** The compiler drives the system linker by default; `--linker` and
  `-C link-arg` exist for unusual targets. `morrow doctor` diagnoses a missing
  linker with the package name to install.
- **Freestanding.** `profile core` emits a static binary with a `_start` the user
  provides (or a minimal one), no libc, no runtime.

## 9.9 Diagnostics

The diagnostic IR:

```text
Diagnostic {
  code: "M1001",
  severity: Error | Warning | Lint | Note,
  message: "use of moved value `data`",
  primary: Label { span, text: "value moved here" },
  secondary: [Label { span, text: "used again here" }],
  notes: [Note { text, span: Option<Span> }],
  fixes: [Fix { applicability: MachineApplicable | MaybeIncorrect,
                 edits: [TextEdit], description }],
  explain: Option<&'static str>,     (* long-form, versioned *)
}
```

Obligations:

- **C-10.** Every error has a stable code and a long-form `explain` page.
  `morrow explain M1001` prints it.
- **C-11.** Every error with an obvious remedy carries a machine-applicable fix,
  and `morrow fix --apply` can apply all of them in one pass.
- **C-12.** A borrow error shows the *chain*: creation of each loan, its last
  use, the conflict point, and the two cheapest remedies with their source
  edits.
- **C-13.** No error message contains an internal identifier, a compiler type
  name, or a hash. `THIR`, `MIR`, `HirId` and `DefId` never appear in user
  output.
- **C-14.** Diagnostics are emitted in source order per file, and the total for
  one file is capped at 20 with a "N more errors" summary. A single edit rarely
  fixes more than a handful, and a wall of cascading errors is a UX failure.
- **C-15.** Every diagnostic is available as JSON (`--message-format=json`) with
  the same structure, for IDE and CI consumption.

The rendered examples in [15 §15.4](15-tooling.md#154-what-a-good-error-looks-like) are normative for tone:
what happened, why, what to do.

## 9.10 Compiler implementation plan

| Phase | Language | Why |
|---|---|---|
| Prototype (v0.1–0.4) | Rust | Fast iteration, good tooling, no bootstrap problem |
| Bootstrap (v0.5–0.9) | Rust + generated Morrow | Derives and generators tested on real code |
| Self-host (v1.0) | Morrow | Credibility, dogfooding, a second implementation as a conformance check |

A **second independent implementation** of the front end (parser + type checker)
is an acceptance criterion for 1.0 ([20 §20.6](20-evolution.md#209-governance)). Two
implementations that agree on the conformance suite are the only credible
definition of "the specification is complete".

## 9.11 Compiler risks

| Risk | Mitigation |
|---|---|
| Borrow checker too strict → user frustration | Measure rejection rate on real code ([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong)); Polonius-style conditional loans; the three escapes in [03 §3.7](03-memory.md#310-patterns-that-matter) |
| Monomorphisation code bloat | `@noMonomorphize`, size thresholds, CGU dedup, measured on the benchmark suite |
| Comptime build blowups | Fuel, caching, `--timings`, budget as a CI gate |
| Backend semantic drift | Interpreter as reference, differential testing |
| Diagnostics quality degrades as features land | Every error code has a test asserting the full rendered text, including the fix |
| Unsoundness in `unsafe` interactions | Aliasing verifier, Miri-style test suite, fuzzing of FFI edges |

## 9.12 Implemented pipeline in v0.3

The reference toolchain implements the front end and three backends, not the
full MIR/borrow-checker design above. Its real pipeline is:

```text
source -> lexer -> parser -> checker -> interpreter
                                 |-> bytecode encoder -> VM (and fused image)
                                 |-> C11 emitter -> C compiler -> native binary
```

- The checker produces the expression type map and all diagnostics.
- The bytecode image is versioned (`MBC1`), checksummed and validated; it is a
  structured checked tree, not MIR and not fixed-width instructions. See
  [25](25-execution-models.md) and `DECISIONS.md` D27.
- The native backend lowers the checked tree to C11 and drives the system C
  compiler. It covers a documented core and refuses the rest with `N001`.
- There is no MIR, no monomorphisation, no borrow checker and no trait
  resolution in this version. The phases above remain the design.

**C-8 applies now.** The conformance suite runs the shared-core program through
the interpreter, the VM, a fused executable and the native backend, and compares
exact output. Backend refusal is reported, never papered over.
