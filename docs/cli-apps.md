# Command-line applications (`std.cli`, `ArgParser`)

`std.cli` contains pure helpers for argument parsing, help text, terminal
styling, tables, progress bars, spinners and cursor control, plus interactive
prompts that read standard input. It pairs with the `Args`, `Env` and `Clock`
capabilities from [sys.md](sys.md).

```morrow
fn main(args: Args) throws IOError {
    var parser = ArgParser.new("demo", "A demo tool")
    parser.flag("verbose", "v", "Enable verbose output")
    parser.option("output", "o", "Output file")
    let parsed = parser.parse(List.of("--verbose", "-o", "out.txt", "input.txt"))?
    print(parsed.flag("verbose"))
    print(parsed.option("output"))
    print(parser.help().contains("--verbose"))
}
```

## `ArgParser`

| Method | Result | Behavior |
|---|---|---|
| `ArgParser.new(name, description)` | `ArgParser` | Create a mutable parser |
| `flag(long, short, help)` | `Unit` | Register a boolean flag; `short` may be empty text |
| `option(long, short, help)` | `Unit` | Register an option that takes a value (`--name value` or `--name=value`) |
| `positional(name, help, required)` | `Unit` | Register a positional argument |
| `command(name, help, parser)` | `Unit` | Register a subcommand with its own parser |
| `parse(args)` | `Result<ParsedArgs, ParseError>` | Parse an argument list |
| `help()` | `Text` | Render usage, options, positionals and commands |

A registered subcommand name takes precedence over a positional at the first
argument, so one parser can mix commands and ordinary positionals. Unknown
options, missing option values, missing required positionals and unexpected
arguments return `ParseError.Invalid` with a specific message. `-h`/`--help`
are recognized out of the box and set `ParsedArgs.help()` instead of failing.

## `ParsedArgs`

| Method | Result | Behavior |
|---|---|---|
| `flag(name)` | `Bool` | True when a flag was given |
| `option(name)` | `Option<Text>` | Last value for an option |
| `optionOr(name, fallback)` | `Text` | Option value or fallback |
| `optionAll(name)` | `List<Text>` | All values in order for a repeatable option |
| `positional(index)` | `Option<Text>` | Positional value by zero-based index |
| `positionals()` | `List<Text>` | All positional values |
| `command()` | `Option<Text>` | Selected subcommand name |
| `commandArgs()` | `Option<ParsedArgs>` | Parsed subcommand arguments |
| `help()` | `Bool` | True when help was requested |

## Terminal helpers

`std.cli.bold`, `dim`, `underline`, `red`, `green`, `yellow`, `blue`, `magenta`,
`cyan`, `white` and `gray` wrap text in ANSI escapes. `std.cli.colorEnabled()`
is a `Bool` hint; the styling functions always return the escaped text so
output is deterministic. Pure builders cover `table(headers, rows)`,
`progressBar(label, current, total, width)`, `spinner(frame, label)`,
`clearLine()`, `clearScreen()`, `cursorUp(n)`, `cursorDown(n)`, `cursorLeft(n)`,
`cursorRight(n)`, `cursorToColumn(column)` and `moveCursor(row, column)`.

## Interactive prompts

| Function | Result | Behavior |
|---|---|---|
| `std.io.ask(prompt)` | `Text` | Print prompt, read one line (panics at end of input) |
| `std.io.readInt(prompt)` | `Result<Int, ParseError>` | Read a line and parse an integer |
| `std.cli.confirm(question, defaultYes)` | `Bool` | Yes/no prompt; empty input uses the default and invalid answers re-prompt |
| `std.cli.select(title, options)` | `Option<Int>` | Numbered menu returning a zero-based index, or `.None` at end of input |

Interactive prompts are not `pure`; calling them from a `pure` function reports
`E010`. See [examples/cli-tool.morrow](../examples/cli-tool.morrow) and
[io.md](io.md).
