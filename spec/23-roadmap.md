# 23 — Development roadmap

Status: **proposal**. Dates are estimates with stated assumptions, not promises.
The honest framing: a general-purpose language with this scope is a decade-scale
effort, and the plan says so.

Current state (v0.7.0): one front end in Rust (lexer, parser, checker) feeds
four execution models: a value-semantics interpreter, a versioned bytecode VM,
a native C11 backend for a documented scalar core, and a fused VM-plus-image
executable with embedded assets and prebuilt-runtime multi-target builds for
five official platforms. The ecosystem adds the `.mpk` package format, path,
git and registry dependencies with lockfiles and offline caches, generated
headers and documentation, Ed25519 signatures, an HTTP registry with accounts
and a hosted website, declarative toolchains and permission-checked
external-command plugins. Project modules and header-based C-library calls in
native builds exist; advanced FFI lowering remains future work.
29 current programs and 10 historical v0.1
examples run or type-check. What is still missing: copy-on-write, traits,
monomorphised generics, concurrency, general FFI, regions, a full borrow
checker, a collector, a fixed-width bytecode lowering and native code for
aggregates. Several CLI commands are stubs. The phases below describe the planned
full compiler and runtime; they are targets, not a description of the current
repository.

## 23.1 Assumptions

- A funded core team of 8–12 engineers for the first three phases, growing to
  25–40 for the ecosystem phase.
- One compiler implementation first (Rust), self-hosting later.
- The specification is written before the implementation, and updated by it.
- No phase starts before the previous phase's exit criteria are met. Scope is cut
  before quality.

## 23.2 Phases

### Phase 0 — Specification and skeleton (months 0–9)

Deliverables:

- this specification, v0.1 → v0.5, with the conformance test format;
- lexer, parser, CST, formatter (both syntaxes), and a printer that round-trips
  the standard library source;
- name resolution and a module/package loader with a manifest parser;
- CI: formatting, linting, docs, deterministic build of the compiler itself.

Exit criteria:

- 100% of the syntax in this document parses, with error recovery for every
  construct;
- the formatter is idempotent on a 50k-line corpus;
- the parser is fuzz-clean for 24 CPU-hours;
- the conformance format is frozen enough to write tests against.

### Phase 1 — Types, ownership, and the first binary (months 9–24)

Deliverables:

- type checker with local inference, generics, traits, error sets;
- MIR, borrow checker (NLL + conditional loans), drop elaboration;
- extend the existing interpreter (the semantics reference) and add a Cranelift
  dev backend behind the conformance suite; the C11 native tier and the bytecode
  VM already exist in v0.3;
- `core` and `alloc` usable; `profile system`; `morrow new/run/build/test/fmt`;
- diagnostics for the 20 most common errors, each with a rendered-text test;
- the three-level word-frequency benchmark ([18](18-progressive.md)) running at
  all three levels, with annotation-rate measurement.

Exit criteria:

- 50k lines of realistic `system`-profile code (a text editor core, an HTTP
  server, a CLI suite) compile and pass tests;
- the borrow checker rejects < 5% of functions in that corpus
  ([00 §0.9](00-vision.md#09-what-would-make-this-design-wrong));
- the interpreter, the VM, the fused executable and every native backend produce
  identical results on the conformance suite;
- no compiler crashes on the fuzz corpus.

**Kill/pivot point.** If annotation rates or rejections miss the gates, redesign
the memory chapter before building the app profile.

### Phase 2 — Application profile and runtime (months 24–40)

Deliverables:

- GC (non-moving, concurrent), `Shared<T>`, the `NoObservableDrop` check;
- M:N scheduler, stackful tasks, cancellation, channels, `par`;
- capabilities, default grants, manifest enforcement, `--sandbox` on Linux/macOS;
- `std` (fs, net, http, json, time, sync, log, crypto primitives);
- LSP with completion, hover, inlay hints, code actions, rename;
- structured concurrency and deterministic mode with replay.

Exit criteria:

- the `app` benchmark suite runs: JSON service, GUI demo, game loop, CLI;
- a deterministic concurrent test reproduces a seeded failure exactly;
- no scheduler/GC symbols in a program that does not use them
  ([10 R-1](10-runtime.md#101-the-runtime-is-a-menu));
- 100k-line incremental build < 1 s on the reference machine.

### Phase 3 — Ecosystem and tooling (months 40–60)

Deliverables:

- registry, lockfile v1, reproducible publishing, signatures and transparency
  log (with a partner);
- `morrow bindgen` for C, C++ shim generator, `morrow audit --full`;
- debugger with task views and deterministic replay;
- official packages: `gui`, `gfx`, `audio`, `image`, `db-*`, `regex`, `tensor`;
- `morrow semver-check`, edition 2029 migration lints.

Exit criteria:

- 500 published packages, 20 of them with > 1k downloads/month;
- a third-party application of 100k+ lines in production (design partners);
- a security review of the `unsafe` inventory of the top 50 packages;
- semver classification accuracy > 99% on the labelled corpus.

### Phase 4 — Portability and specialised targets (months 60–78)

Deliverables:

- Wasm target (single-threaded, no tasks in v1; then stackless suspension per U7);
- embedded profile with `StaticAlloc`, board support packages;
- plugin ABI v1 and a sandboxed plugin host;
- GPU kernels (subset per U6);
- cross-compilation matrix: x86_64, aarch64, riscv64, thumbv7em, wasm32.

Exit criteria:

- a freestanding binary under 16 KiB for hello-world on `core`;
- the plugin ABI passes a version-skew test (host 1.1 loads plugin 1.0);
- Wasm demo in a browser with no `std` network access.

### Phase 5 — Self-hosting and 1.0 (months 78–108)

Deliverables:

- compiler front end in Morrow, then the whole compiler (incremental path);
- second independent implementation of the front end (parser + type checker) as
  a conformance check;
- specification 1.0, ISO-style formatting, and the conformance suite v1;
- editions 2026/2029/2032 supported by one compiler;
- stability guarantees in force ([20 §20.6](20-evolution.md#206-stability-tiers)).

Exit criteria:

- the compiler compiles itself reproducibly, and the binary matches the source
  hash;
- both front ends agree on the full conformance suite and on diagnostics codes
  (not necessarily text);
- a 1M-line codebase builds in the documented time budget;
- no open soundness bugs in safe code for 6 months of fuzzing and audit.

## 23.3 What is deliberately not scheduled

| Item | Why |
|---|---|
| Full effect polymorphism | after measurement; U1 |
| Dependent types | rejected ([21 §21.30](21-tradeoffs.md#2130-attractive-but-rejected)); no plan |
| Full ABI stability | rejected ([20 §20.5](20-evolution.md#205-abi-policy)) |
| Hot code reloading | a library/tooling concern, not a language feature |
| A second standard library | one library, one way |
| Mobile platform SDKs | partner projects, not core |
| Formal verification of arbitrary code | research; U5 at most |

## 23.4 Staffing by phase (engineer-years, approximate)

| Area | P0 | P1 | P2 | P3 | P4 | P5 |
|---|---|---|---|---|---|---|
| Front end (lex/parse/name) | 3 | 3 | 1 | 1 | 1 | 2 |
| Type/ownership/effects | 2 | 6 | 4 | 3 | 2 | 4 |
| MIR/optimiser/backends | 1 | 4 | 4 | 3 | 4 | 3 |
| Runtime (GC/sched) | 0 | 1 | 5 | 2 | 3 | 1 |
| Stdlib | 0 | 2 | 4 | 5 | 3 | 2 |
| Tooling (CLI/LSP/debug) | 2 | 3 | 4 | 5 | 3 | 2 |
| Spec/conformance | 2 | 2 | 2 | 3 | 2 | 3 |
| Security/audit | 0 | 1 | 2 | 3 | 3 | 2 |
| Community/docs | 0 | 1 | 2 | 4 | 4 | 3 |
| **Total** | **10** | **23** | **28** | **29** | **25** | **22** |

These are optimistic. The two most common ways this plan fails are
(a) the memory model's annotation rate requiring a redesign in phase 1, and
(b) runtime performance in phase 2 requiring a scheduler rewrite.

## 23.5 Risk register

| Risk | Probability | Impact | Mitigation | Trigger to act |
|---|---|---|---|---|
| Region inference needs too many annotations | medium | high | measurement in P1; fallback U2 | > 5% of functions annotated |
| Borrow checker rejects real code | medium | high | Polonius-style loans; three escapes; corpus | > 1 in 20 functions |
| Compile times miss targets | medium | high | queries, parallelism, budgets | > 8 s per 100k lines |
| GC pauses unacceptable | medium | medium | concurrent non-moving; `system` profile | p99 > 5 ms |
| Text/JSON performance below Rust | low | medium | zero-copy design, COW elision | > 25% slower on the suite |
| Ecosystem never forms | medium | high | official packages, C interop, generators | < 200 packages by month 54 |
| Security incident in std | low | very high | small std, audits, reproducible builds, fuzzing | any memory-safety bug in safe code |
| Compiler unsoundness | medium | very high | Miri-style suite, aliasing verifier, formal review of `unsafe` | any safe-code UB report |
| Governance capture | low | high | foundation before 1.0, public RFCs | any decision without an RFC |
| Burnout / funding gap | medium | very high | phased scope, cut P4 before P1 quality | two missed phase exits |

## 23.6 Go/no-go gates

The project should stop, or narrow to a smaller language, if any of these is true
at the end of phase 2:

1. The three-level word-frequency program is not expressible at all three levels
   with the same language.
2. The annotation-rate gate is missed by more than 2×.
3. Safe code has an open soundness hole that the team cannot fix without
   redefining the memory model.
4. The `app` profile cannot run a 10k-request/s JSON service on the reference
   machine without a GC pause above 5 ms p99.
5. Repairing a common beginner error requires reading a specification chapter
   rather than the error message.

A language that ships despite these failures is a language that will be rewritten
in ten years. The gates exist so the rewrite happens on paper instead.

## 23.7 What "done" means for 1.0

The v0.3 interpreter is a semantic reference, not a 1.0 implementation. "Done"
below is the release bar, not a claim about the current build.

Not "all features". 1.0 means:

- the specification is complete enough for a second implementation;
- safe code is memory-safe and data-race-free, with no open soundness bugs;
- the conformance suite passes on three backends and two targets;
- the standard library's `core`/`alloc` are frozen and `std` is stable;
- a beginner can write, test and ship a program without leaving the toolchain;
- a systems programmer can write a driver or a kernel component in the same
  language, in `profile core`, with no runtime;
- the registry can reproduce every published package bit for bit;
- the governance and the money outlive the founders.

That is a high bar. It is the bar the brief asks for.
