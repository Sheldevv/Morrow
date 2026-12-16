# 19 — Learning and teaching Morrow

Status: **normative** for the teaching order and terminology; the curriculum is a
recommendation, not a rule.

## 19.1 The promise to a beginner

A beginner can write a working program in the first ten minutes and can read
every line of it. That program MUST NOT require understanding:

- memory allocation, ownership, borrowing, regions, or lifetimes;
- threads, tasks, async, or executors;
- traits, generics, higher-order functions, or monads;
- the difference between `view T` and `mut T`;
- capabilities, effects, profiles, or manifests.

The first program is:

```morrow
fn main() {
    print("Hello, world!")
}
```

The second is arithmetic, a variable, and an `if`. The third is a loop. At no
point does the beginner meet a concept whose only purpose is to satisfy the
compiler.

The compiler helps: when the beginner writes code that needs a view, it inserts
it and says so in the editor (`&names` inlay hint). When a value is moved, the
error names the move and offers a copy. When a type cannot be inferred, the
fix-it writes the annotation.

## 19.2 The curriculum, in order

| Stage | Concept | Program | What is deliberately absent |
|---|---|---|---|
| 1 | Values, `let`/`var`, printing | temperature converter | types beyond `Int`/`Float`/`Text` |
| 2 | `if`, `while`, `for`, ranges | FizzBuzz, sum of a list | iterators as a concept |
| 3 | Functions, parameters, return values | unit conversions, a menu | closures, generics |
| 4 | `List`, `Map`, `Set`, `for` over them | word count (level 1) | allocation, hashing |
| 5 | `enum` + `match` | a command parser, a tiny calculator | traits, `dyn` |
| 6 | `type` + `extend` + error handling | a to-do CLI with JSON | regions, capabilities |
| 7 | Closures and `dyn` | sort by key, a tiny GUI | monomorphisation |
| 8 | Generics and traits | a generic stack, a shape hierarchy | variance, object safety |
| 9 | Capabilities and profiles | a file tool that only reads its directory | sandbox internals |
| 10 | Tasks and scopes | fetching many URLs | schedulers, work stealing |
| 11 | Regions and arenas | word count (level 3) | GC internals |
| 12 | Effects, `pure`, `unsafe` | a parser with no allocation, then an FFI wrapper | the borrow checker's algorithm |

Every stage is a *complete* program the learner can run and modify. Nothing is a
"toy" that must be thrown away to become real: stage 6's to-do CLI becomes the
application in [17.23](17-examples.md#1723-a-complete-small-application) with the
addition of tests.

## 19.3 The three ideas that are taught last, on purpose

**Regions.** A beginner never needs a lifetime. Views are inserted, stored
borrows are rare, and the compiler's messages avoid the word "region" until the
learner writes one. When regions are introduced (stage 11), the learner already
knows `&T` from experience, so `view T` has a referent.

**Concurrency.** Tasks are introduced after error handling and collections,
because `scope`/`spawn` are only meaningful once you can read and write data
safely. The first concurrent program is `par.map` on a list — no locks, no
channels, no `Send`.

**Unsafe.** It is introduced last, as a *tool for talking to hardware and C*, not
as a performance escape hatch. The chapter's exercises are FFI wrappers with
`safety:` comments, because that is what unsafe is for.

## 19.4 Terminology discipline

One concept, one word, everywhere: docs, errors, IDE, book, talks.

| Concept | The only word | Never called |
|---|---|---|
| non-owning reference | **view** | reference, borrow, pointer |
| exclusive view | **write view** (`mut T`) | mutable reference, `&mut` |
| shared view | **read view** (`view T`) | shared reference, `&` |
| region with a lifetime | **region** | lifetime, scope, arena (arena is a *kind* of region) |
| automatically freed memory | **runtime heap** | GC heap, managed heap |
| authority token | **capability** | permission, handle, token |
| inferred cost/control fact | **effect** | capability, permission |
| build-wide contract | **profile** | mode, flavour, target |
| error-carrying return | **error set** | throws clause, exception spec |
| trait used dynamically | **`dyn` trait** | interface object, virtual class |

**L-1.** Errors, docs, the language server and the book use this table. A
synonym is a bug, because a learner who reads two words for one concept assumes
two concepts.

## 19.5 The ten errors every beginner hits, and what the compiler says

These are the teaching moments, and they are specified as text.

1. **Missing `?`** → "this call can fail; add `?` to propagate, or `catch` to
   handle" with both edits.
2. **`Int` vs `Float`** → "no implicit numeric conversion by default; use an
   explicit `as Float` cast or opt into a leniency profile" with an edit that
   names the conversion.
3. **Using a moved value** → shows the move, explains why no copy exists, offers
   a read view.
4. **Rebinding a `let`** → "`let` bindings are immutable; use `var`" with the
   keyword edit.
5. **Missing match arm** → lists the variants and inserts them.
6. **Wrong index type** → "indices are integers; `len()` returns `Int`" (no
   surprise conversion).
7. **Mutable method on an immutable binding** → "`deposit` needs a write view;
   `account` is a `let`; use `var`" with the edit.
8. **Capability not granted** → shows the manifest line.
9. **Missing return type in a recursive function** → writes the type from the
   first `return`.
10. **Task result ignored** → "`spawn` returns a `Task`; drop it to cancel at
    scope exit, or `value()` to join" with both fixes.

Each of these has a test asserting the rendered text, per
[09 C-12](09-compiler.md#99-diagnostics).

## 19.6 Documentation

- **The book** (`morrow book`) is task-oriented: "read a file", "serve HTTP",
  "write a game loop", "call a C library". It is written for the stage the reader
  is at, and every chapter names the stage.
- **The reference** is this specification, generated as HTML with cross-links and
  a search index.
- **The standard library docs** show effects, capabilities, cost badges and the
  `unsafe` status of every item ([15 §15.7](15-tooling.md#157-documentation)).
- **Examples in docs are doctests.** An example that does not compile fails CI.
- **Every error code has an explain page**, reachable from the diagnostic and
  from `morrow explain`.

## 19.7 Exercises and the REPL

The planned REPL is the zero-friction start: `morrow repl` (not implemented in
the reference CLI yet), then

```text
> 2 + 2
4 : Int
> let names = ["Ada", "Grace"]
> names.map(|n| n.len())
[3, 5] : List<Int>
```

`:type`, `:effects` and `:docs` answer the three questions a learner has:
what is this, what does it cost, how do I use it.

Exercises are checked with `morrow test`; a failing exercise prints the first
failing expectation, not a stack trace.

## 19.8 Teaching concurrency without fear

The order matters:

1. `par.map` on a list (no shared state).
2. `scope` + `spawn` + `value` (structured, no shared state).
3. Channels (ownership transfer, no locks).
4. `Mutex` and `Atomic` (shared state, explicit orders).
5. `select` and cancellation.
6. Deterministic replay for debugging.

The first three need no synchronisation knowledge, and they cover most programs.
The fourth is taught with the sentence "if you need this, you probably want a
channel or an arena instead", which is true most of the time.

## 19.9 What not to teach early

- **The borrow checker as a topic.** It is a compiler implementation detail. The
  learner meets it through errors, with fixes, not through a chapter on NLL.
- **Monomorphisation and vtable layout.** Cost is taught as `free` / `bounded` /
  `explicit` ([16 §16.1](16-performance.md#161-the-cost-model-as-a-contract)), not as
  codegen.
- **The effect lattice.** `pure` is taught as a promise you can make, not as a
  row type.
- **Editioning and semver.** A beginner's project never needs them; they are
  chapter 20 material for library authors.
- **`unsafe`.** Last, and only with a hardware or C reason.

## 19.10 Accessibility

- The compiler's messages are plain language, one sentence per idea, and do not
  rely on colour ([15 §15.4](15-tooling.md#154-what-a-good-error-looks-like)).
- The book is available as plain text and HTML, with no JavaScript requirement.
- The REPL works over SSH and in a pipe.
- Error codes are stable, so a search for `M1001` finds the explanation in any
  language the community has translated.
- Diagnostics are translatable; code and spans are not.

## 19.11 Measuring learnability

A language's learnability is measurable, and the roadmap gates on it:

| Measure | Method | Target |
|---|---|---|
| Time to first working program | observed sessions, 20 beginners | < 10 min |
| Time to a program with a file and an error path | observed sessions | < 60 min |
| Errors per 100 lines in week 1 | compiler telemetry, opt-in only | < 8 |
| Fraction of errors with an accepted fix-it | IDE telemetry, opt-in | > 50% |
| Concepts a learner can name after stage 6 | short interview | 6/6 from §19.4 |
| Time to a correct concurrent program | exercise, 20 learners | < 45 min |

No telemetry is collected without explicit opt-in, and the raw data stays on the
user's machine unless they export it. A language that measures its learners must
earn their trust first.
