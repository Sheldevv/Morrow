# 18 — Progressive control: one task at three levels

This chapter is a design sketch of the central claim. The task is a word-frequency
analyzer, written three times at the three proof levels of
[00 §0.2](00-vision.md#02-the-thesis). The examples show how the levels are meant
to relate. **They are not runnable in v0.2:** the reference interpreter implements
only the core language, and APIs such as `Map.update`, `entries`, `sortByDescending`,
`MappedFile`, regions and `From` error conversion are design-only. Collections in
v0.2 are eager, so `.collect()` and lazy iterators are not part of these current
APIs. The runnable word counter is
[`examples/wordcount.morrow`](../examples/wordcount.morrow).

The input is `book.txt`, about 1 MB of UTF-8. The output is the ten most frequent
words with counts.

---

## 18.1 Level 1 — inferred: the beginner version

```morrow
use std.fs.Fs
use std.map.Entry

fn main(fs: Fs) throws IOError {
    let text = fs.readText("book.txt")?

    var counts: Map<Text, Int> = Map.new()
    for word in text.splitWhitespace() {
        let clean = word.trim().toLower()
        if !clean.isEmpty() {
            counts.update(clean, 0, |n| n + 1)
        }
    }

    var ranked: List<Entry<Text, Int>> = counts.entries()
    ranked.sortByDescending(|entry| entry.value)

    for entry in ranked.take(10) {
        print("{entry.key}: {entry.value}")
    }
}
```

What the beginner wrote: a file read, a map, a loop, a sort, a print. What they
did **not** write:

- a type annotation except `counts` (needed because `Map.new()` has nothing to
  infer from);
- a lifetime, a region, a reference, a clone discipline;
- an allocator, a memory strategy, or a destructor;
- an async keyword, a runtime initialisation, or a thread pool.

What the compiler inserted and checked:

- a read view of `text` for `splitWhitespace`;
- an owned `Text` for each cleaned word inserted into the map (moved, not copied);
- a read view for `sortByDescending`'s closure;
- drop ordering at the end of `main` (map, then text);
- the `alloc` and `block` effects, and the `Fs` capability.

Cost: one `Text` allocation per distinct word, one map growth per new key, one
sort. That is the obvious cost of the obvious algorithm, and `--explain=cost`
confirms it.

---

## 18.2 Level 2 — checked: streaming, typed errors, concurrency

The file is now a log that does not fit in memory, and the program must report
useful errors and use all cores.

```morrow
use std.fs.Fs
use std.map.Entry
use std.task.{par, Task}

enum AnalyzeError {
    Io(IOError),
    NoWords,
}

extend AnalyzeError : Error {
    fn message(self: view AnalyzeError) -> Text {
        match self {
            .Io(e) => "could not read the input: {e.message()}"
            .NoWords => "the input contained no words"
        }
    }
}

extend AnalyzeError : From<IOError> {
    fn from(e: IOError) -> AnalyzeError = .Io(e)
}

/// Counts one chunk and returns a partial table.
fn countChunk(chunk: view Text) -> Map<Text, Int> {
    var counts: Map<Text, Int> = Map.new()
    for word in chunk.splitWhitespace() {
        let clean = word.trim().toLower()
        if !clean.isEmpty() {
            counts.update(clean, 0, |n| n + 1)
        }
    }
    return counts
}

fn merge(into: mut Map<Text, Int>, from: Map<Text, Int>) {
    for entry in from.entries() {
        *into.getOrInsert(entry.key.clone(), 0) += entry.value
    }
}

fn analyze(fs: Fs, path: view Text) -> Map<Text, Int> throws AnalyzeError {
    let file = fs.open(path)?
    var seenWords = 0
    var total: Map<Text, Int> = Map.new()

    // Bounded pipeline: at most `maxInFlight` chunks are resident.
    for batch in file.chunkBatches(chunk: 4 * 1024 * 1024, maxInFlight: 8) {
        let partials: List<Map<Text, Int>> = par.map(batch, |chunk| countChunk(chunk))
        for partial in partials {
            seenWords += partial.len()
            merge(total, partial)
        }
    }
    if seenWords == 0 { throw AnalyzeError.NoWords }
    return total
}

fn main(fs: Fs) throws AnalyzeError {
    let counts = analyze(fs, "book.txt")?
    var ranked: List<Entry<Text, Int>> = counts.entries()
    ranked.sortByDescending(|entry| entry.value)
    for entry in ranked.take(10) { print("{entry.key}: {entry.value}") }
}
```

New at this level:

- **An error enum with a source chain.** `?` widens `IOError` through `From`.
  The caller sees a typed failure, not a stack trace. Design-only: v0.2 has no
  `From` adaptation; a call must declare the callee's error in its `throws` set,
  or handle it with `catch`.
- **Streaming.** `chunkBatches(maxInFlight: 8)` bounds the resident input to
  eight 4 MiB chunks; the map holds one owned key per distinct word, which is the
  real working set.
- **Data parallelism without a thread API.** `par.map` splits the list, runs one
  task per worker, and returns results in input order. There is no lock, no
  channel, no `spawn` in this version, and still no data race: each task owns its
  chunk and its map.
- **One write view used as a place.** `*into.getOrInsert(...) += ...` is the only
  place where the `*` dereference appears, and it is visible precisely because a
  method handed back a write view.

The step up cost four concepts (typed error, streaming, `par.map`, write view) and
zero rewrites: `countChunk` is the body of the beginner's loop, unchanged.

This version is still valid at level 1: delete the error enum and `?`, and it
runs. The reverse is not true, which is the point of the
[ladder](00-vision.md#06-the-portability-ladder).

---

## 18.3 Level 3 — ruled: zero-copy, arenas, no runtime

The input is 20 GB of log files on a machine with a strict memory budget and a
100 ms tail-latency target. The program now:

- memory-maps each file (no read into a `Text`);
- parses words as **views** into the mapped bytes (no per-word allocation);
- hashes in an arena-backed table that is freed once per file;
- keeps ranking memory constant (a ten-element list);
- runs in `profile system` (no GC). It cannot run in `realtime`, because file
  I/O and page faults are `block`; the *counting core* is realtime-compatible
  when the bytes are preloaded and the table has a fixed capacity.

```morrow
use std.fs.{Fs, MappedFile}
use std.hash.FxHasher

fn main(fs: Fs) throws IOError {
    let mapping = MappedFile.open(fs, "logs/2026-12-13.log")?
    let bytes = mapping.bytes()                 // view List<u8>, valid while `mapping` lives

    region scratch {                            // arena: one bulk free at '}'
        var counts: Map<Text, Int> = Map.in(scratch)

        for span in bytes.wordSpans() {          // view List<u8> views into the mapping
            if span.len() < 2 { continue }
            let word = Text.fromUtf8(span) catch (e) { continue }
            counts.update(word, 0, |n| *n + 1)   // key is a view: copied, not cloned
        }

        var top: List<(view Text, Int)> = List.in(scratch)
        for entry in counts.entries() {
            let count = *entry.value
            if top.len() < 10 {
                top.push((entry.key, count))
                top.sortBy(|e| e.1)
            } else if count > top[0].1 {
                top[0] = (entry.key, count)
                top.sortBy(|e| e.1)
            }
        }
        top.reverse()

        for (word, count) in top { print("{word}: {count}") }
    }
    // Arena freed in one operation; mapping unmapped when `mapping` drops.
}
```

What is different, and why each difference exists:

| Change | Why | What stayed the same |
|---|---|---|
| `MappedFile` instead of `readText` | zero copies; the OS pages what is needed | `fs`, errors, `?` |
| keys are `view Text` views into the mapping (design-only) | no per-word allocation | `Map`, `update`, `entries` |
| `Map.in(scratch)` | one bulk free; no per-entry free | the map API |
| views never outlive the mapping | no copying, enforced by the region rules | `update`, `entries` |
| a ten-element top list | constant ranking memory | `sortBy`, indexing |
| `Mutex`-free | one task per file; parallelism is across files | no locks anywhere |

The advanced version is **safe code end to end**: no `unsafe`, no raw pointers,
no manual `free`. The one place where the programmer takes control is in the
*type annotation* (`Map<Text, Int, FxHasher>`) and the `region` block, and those
are checked. That is the design's answer to "performance requires abandoning the
language's model": it does not. It requires saying where memory comes from. Both
constructs are design-only in the reference interpreter.

The code is a single function on purpose. A reusable version that **returns**
arena data must name both regions in its signature (`fn count<'a, 'r>(bytes:
view List<u8>@'a, arena: Region@'r) -> Map<Text, Int>@'r`), which is exactly what
[17.10](17-examples.md#1710-error-handling) shows for a borrowed view. Keeping
the arena local to `main` keeps the example honest and short; the region label on
the block is the only annotation the compiler needs.

### The same code at three profiles

| Profile | Compiles? | What changes |
|---|---|---|
| `app` | yes | `Arena.new` uses the GC heap for the arena metadata; the collector never sees the arena's contents |
| `system` | yes | arena uses `SystemAlloc`; no GC is linked |
| `realtime` | **no** | `MappedFile` is `block` and allocates; a realtime build is rejected at the first of those calls |

The `realtime` row is honest, and it is the place where the three-level story
has a real edge: **file I/O cannot be realtime**, in any language. What is
realtime-compatible is the counting core: with a preloaded buffer and a
fixed-capacity table, the loop has no `alloc`, no `block`, no `panic`, and the
compiler proves it. The difference is the input source and one data structure,
not the language or the algorithm.

---

## 18.4 What the three versions demonstrate

| Property | Level 1 | Level 2 | Level 3 |
|---|---|---|---|
| Lines of code | 21 | 60 | 32 |
| Explicit types | 2 | 8 | 5 |
| Allocations per distinct word | 1 | 1 | 0 |
| Locks | 0 | 0 | 0 |
| `unsafe` blocks | 0 | 0 | 0 |
| Region annotations | 0 | 0 | 1 (`region scratch`, plus its use site) |
| Knowledge required | variables, loops, maps | errors, streams, tasks | regions, arenas, mapping, cache behaviour |
| Error handling | `throws IOError` + `?` | typed enum + `From` | same |
| Works in `profile core` | no | no | no (needs `fs`) |

The interesting row is the last one. None of the versions is a systems program,
because all three read files. A kernel would use the same language with different
capabilities (none) and different I/O primitives — not a different language.

The second interesting row is `unsafe`: zero in all three. The performance
version did not need to leave safe code. That is the strongest evidence the
memory model is doing its job: **the control an expert needs is expressible as
types, not as promises.**

---

## 18.5 What would falsify this chapter

If, in the prototype, the level-3 version required `unsafe` for the common case,
or its annotations leaked into level-1 code (forcing a beginner to write `view Text`
or `arena`), then the three-level thesis would be wrong. The measurements are
defined in [00 §0.9](00-vision.md#09-what-would-make-this-design-wrong):

- annotation rate in application code (target < 5% of functions declare a region);
- `unsafe` rate in performance-sensitive application code (target: zero for the
  benchmark suite's non-FFI programs);
- capability plumbing rate (target < 15% of functions take a capability).

These are gates, not hopes. If the prototype misses them, the memory chapter is
the first thing to redesign.
