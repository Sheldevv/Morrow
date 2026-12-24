# Lesson 9 — What comes next

You have met the core of Morrow: values, choices, loops, functions, lists,
sets, maps, records, enums, errors and files. This lesson helps you keep going.

## Read error messages calmly

When Morrow reports an error, it shows:

1. The file name and line number.
2. An error code such as `T032`.
3. The line of code that caused the problem.

Read the message, look at that line, and change one thing at a time. Common
mistakes are a missing quote, a missing brace, a wrong type, or calling a
method that does not exist.

## Test your work

Morrow has built-in tests. Mark a test with `@test` and check a condition with
`assert`. `assert` needs a condition and a message:

```morrow
fn double(number: Int) -> Int = number * 2

@test
fn doubleWorks() {
    assert(double(4) == 8, "doubling 4 should give 8")
}

fn main() {
    print(double(21))
}
```

Run the tests with:

```bash
morrow test your-file.morrow
```

The test runner prints `ok` for each passing test. If the condition is false,
it shows your message.

## Use the Playground and examples

The [Playground](https://morrow.sheldi.online/#/playground) lets you edit and
run programs in a browser. Change one example at a time to see what happens.

The [example programs](https://github.com/Sheldevv/Morrow/blob/main/spec/17-examples.md)
number 23 short programs. Each one is runnable today and shows a realistic use
of the language: closures, JSON, files, errors, small games and complete
applications. Every section also says which advanced features are still future
design.

## What is not in Morrow yet

The advanced Docs describe some planned features. They do not work today:
user-defined traits, user-written generic types, `@derive`, `Box`, `comptime`,
C interoperability, async or parallel tasks, the plugin ABI, raw pointers,
memory-mapped hardware access, and window or graphics backends. User generic
functions and generic methods do work, and built-in collections include
`Queue`, `Stack`, `Deque` and `TextBuilder`. Morrow's design documents explain
the plans. Learn stays with what works now so every program you write can run.

## Practice projects

Try these small projects to make the ideas stick:

1. **Receipt printer** — store item names and prices, calculate tax and print
   a total.
2. **Guessing game** — keep a secret number, read a guess with `std.io`, and
   print "higher" or "lower".
3. **Word counter** — read a file with `Fs`, split it with `splitWhitespace`,
   and count words in a `Map<Text, Int>`.
4. **Task list** — store tasks as records in a list, mark them done, and save
   them to a file.
5. **Number statistics** — read a list of numbers, then print the smallest,
   largest and average.

When you need exact details, open the [Docs](https://morrow.sheldi.online/#/docs).
The reference chapters describe every rule of the language, and the
[implementation status](https://github.com/Sheldevv/Morrow/blob/main/IMPLEMENTATION_STATUS.md)
always says what is ready to use today.
