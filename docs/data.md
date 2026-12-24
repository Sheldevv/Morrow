# Data formats (`std.data` and `Json`)

Morrow provides the built-in `Json` type plus CSV, TOML and XML support in the
`std.data` namespace. All format errors are explicit `Result` values and never
panic on malformed input.

```morrow
fn main() {
    let rows = std.data.parseCsv("name,age\nAda,36\nLinus,55").unwrap()
    print(rows)
    print(std.data.formatCsv(rows))

    let config = std.data.parseToml("title = \"Morrow\"\ncount = 3\n").unwrap()
    print(config.text("title"))
    print(config.int("count"))

    let tree = std.data.parseXml("<root id=\"1\"><item>hi</item></root>").unwrap()
    print(tree.text("tag"))
    print(Json.stringify(tree).unwrap())
}
```

## JSON

`Json` remains the predeclared dynamic JSON type: `Json.parse(text)` returns
`Result<Json, JsonError>`, `Json.stringify(value)` encodes values,
`Json.encode<T>(value)` and `Json.decode<T>(text)` convert between `Json` and
declared types, `Json.isValid(text)` returns `Bool`, and accessors such as
`text`, `int`, `bool`, `object`, `array`, `get`, `at` read structured values.
See [json.morrow](../examples/json.morrow) and
[json-decode.morrow](../examples/json-decode.morrow).

## CSV

| Function | Result | Behavior |
|---|---|---|
| `std.data.parseCsv(text)` | `Result<List<List<Text>>, ParseError>` | Comma-separated rows with quoted fields and doubled quotes |
| `std.data.parseCsvWith(text, delimiter)` | `Result<List<List<Text>>, ParseError>` | Single-character delimiter |
| `std.data.formatCsv(rows)` | `Text` | Format rows as comma-separated text, quoting when needed |
| `std.data.formatCsvWith(rows, delimiter)` | `Text` | Format rows with a one-character delimiter |

Empty lines are preserved as empty rows. An unterminated quote or a delimiter
that is not exactly one character returns `ParseError.Invalid`. `formatCsv`
panics for an invalid delimiter argument; use a valid one-character delimiter.

## TOML

`std.data.parseToml(text)` returns `Result<Json, ParseError>` for the practical
TOML subset: bare and quoted keys, dotted keys, basic and literal strings,
integers, floats, booleans, arrays and tables. `std.data.formatToml(value)`
returns `Result<Text, ParseError>` for JSON objects (including values produced
by `parseToml`). Non-object roots return `.Err(ParseError.Invalid(...))`.
Malformed lines, duplicate keys and unterminated strings return errors.

## XML

`std.data.parseXml(text)` builds a `Json` tree with the shape
`{ "tag": Text, "attributes": { ... }, "children": [ ... ], "text": Text }`.
Elements, attributes, nested children, self-closing tags, comments, XML
declarations and the common entities (`&lt;`, `&gt;`, `&amp;`, `&quot;`,
`&apos;`, numeric entities) are supported. Mismatched or unclosed tags return
`ParseError.Invalid`. `std.data.formatXml(value)` requires that tree shape and
returns `Result<Text, ParseError>`; escaping is applied to text and attribute
values.

All four formats operate on in-memory text. Streaming parsers are not yet
implemented. Native builds refuse these functions with `N001`.
