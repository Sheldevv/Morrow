# Learn Morrow

Welcome! This area teaches Morrow from zero. You do not need to know how to
program before you start.

Read the lessons in order. Each lesson explains one idea in plain words, then
shows a small complete program you can run and change.

## How to run a program

You need Morrow installed. If you built it from source, the command is
`./target/debug/morrow`. If you installed a release, the command is `morrow`.

Save a program in a file such as `hello.morrow`, then run:

```bash
morrow run hello.morrow
```

You can also open the [Playground](https://morrow.sheldi.online/#/playground),
pick an example, press **Run**, and see the output in your browser. There is
nothing to install for the Playground.

## Lessons

1. [Your first program](01-your-first-program.md) — write and run a program.
2. [Values and variables](02-values-and-variables.md) — store numbers, text and true/false values.
3. [Making choices](03-making-choices.md) — use `if`, `else` and comparisons.
4. [Repeating actions](04-repeating-actions.md) — repeat work with `for` and `while`.
5. [Functions](05-functions.md) — name a piece of work and use it again.
6. [Lists, maps and maybe-values](06-collections.md) — work with groups of data.
7. [Records and enums](07-records-and-enums.md) — group related data and make choices with `match`.
8. [Errors and files](08-errors-and-files.md) — handle failures and read or write files.
9. [What comes next](09-what-comes-next.md) — testing, reading errors and where to go next.

## Learn and Docs

**Learn** teaches the language step by step. It only uses features that work
today. **Docs** keeps the deeper reference material, the language
specification, and notes about features planned for later.

When you finish these lessons, the [runbook examples](https://github.com/Sheldevv/Morrow/blob/main/spec/17-examples.md)
and the [Docs](https://morrow.sheldi.online/#/docs) are the next stop.
