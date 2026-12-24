# Text (`std.text`)

Morrow's built-in `Text` type is immutable UTF-8 text. The foundational
`std.text` functions give the same operations qualified names, so they work
without importing a separate module. `Text` methods such as `text.trim()` remain
available and have the same behavior. `TextBuilder` is a mutable UTF-8 buffer
for joining many pieces without repeated allocation.

Backend note: the interpreter, bytecode VM and fused VM support the complete
`std.text` API. The native compiler currently supports the built-in `Text`
methods `len`, `isEmpty`, `trim`, `contains`, `startsWith`, `endsWith`, `split`,
`splitWhitespace`, `lines`, `bytes`, `replace`, `indexOf`, `lastIndexOf`,
`slice` and `clone`; its `toLower`/`toUpper` map ASCII only (a documented
non-`N001` limit), and qualified `std.text.*` helpers, codecs, `TextBuilder`,
`Regex`, `Char` and `Bytes` report `N001` natively. See
[backends.md](backends.md) for the matrix and updates.

```morrow
use std.text

fn main() {
    let clean = std.text.trim("  hi  ")
    let parts = std.text.split("a,b,c", ",")
    let joined = std.text.join(parts, ", ")
    print(clean)
    print(joined)
    print(std.text.toUpper("morrow"))
    let bytes = std.text.encodeUtf8("Aé")
    print(bytes)
    let decoded = std.text.decodeUtf8(bytes) catch (_error) { "" }
    print(decoded)
    var builder = TextBuilder.new()
    builder.append("hé")
    builder.appendChar('😀')
    print(builder.build())
    print(std.text.encodeHex("hé"))
    print(std.text.encodeBase64("hé😀"))
}
```

`use std.text` is optional and explicit; qualified `std.text.*` calls work
without it.

## Functions

| Function | Result | Behavior |
|---|---|---|
| `trim(text)` | `Text` | Remove leading and trailing Unicode whitespace |
| `toLower(text)` | `Text` | Convert to lowercase |
| `toUpper(text)` | `Text` | Convert to uppercase |
| `split(text, separator)` | `Text[]` | Split on every occurrence of `separator` |
| `splitWhitespace(text)` | `Text[]` | Split on runs of Unicode whitespace; empty parts are dropped |
| `join(items, separator)` | `Text` | Join a `Text[]` or fixed text array with `separator` between items |
| `contains(text, needle)` | `Bool` | True when `text` contains `needle` |
| `startsWith(text, prefix)` | `Bool` | True when `text` starts with `prefix` |
| `endsWith(text, suffix)` | `Bool` | True when `text` ends with `suffix` |
| `replace(text, from, to)` | `Text` | Replace every occurrence of `from` with `to` |
| `chars(text)` | `Char[]` | Unicode scalar values of `text` |
| `lines(text)` | `Text[]` | Lines split on `\n` or `\r\n` |
| `bytes(text)` | `Int[]` | UTF-8 bytes, each from 0 to 255 |
| `encodeUtf8(text)` | `Int[]` | Encode `text` as UTF-8 bytes, each from 0 to 255; same result as `bytes(text)` |
| `decodeUtf8(bytes)` | `Result<Text, ParseError>` | Decode UTF-8 from an `Int[]` or fixed `Int[N]`; returns `.Ok(text)` or `.Err(ParseError.Invalid { message })` |
| `repeat(text, count)` | `Text` | Repeat `text` `count` times; zero returns empty text; a negative count panics; an oversized result panics instead of aborting |
| `encodeHex(text)` | `Text` | Encode the UTF-8 bytes of `text` as lowercase hexadecimal |
| `decodeHex(text)` | `Result<Text, ParseError>` | Decode hexadecimal text with upper or lower case digits to UTF-8 text |
| `encodeBase64(text)` | `Text` | Encode the UTF-8 bytes of `text` as padded standard Base64 |
| `decodeBase64(text)` | `Result<Text, ParseError>` | Decode strict padded standard Base64 to UTF-8 text |
| `codePoints(text)` | `Int[]` | Unicode scalar values of `text` as integers |
| `fromCodePoints(codes)` | `Result<Text, ParseError>` | Build text from Unicode scalar values; rejects surrogates and values above `0x10FFFF` |
| `charAt(text, index)` | `Char?` | Character at a Unicode character index, or `.None` when out of bounds |

All functions are pure: a `pure` function may call them. They do not change
their arguments. `std.text.len` and `parseInt` are not separate qualified
functions; use the existing `Text.len()` method and `Text.parseInt()` method.
`Text.bytes()` remains the method form of `std.text.bytes`.
`Text.codePoints()` and `Text.charAt(index)` are method forms of the
qualified helpers. `Text.indexOf`, `Text.lastIndexOf`, `Text.slice`,
`Text.codePointAt` and `Text.charAt` are available directly on `Text`.

## Unicode-aware `Text` methods

Text indexes count Unicode characters (scalar values), never UTF-8 bytes. In
`"hé😀"`, index `0` is `h`, index `1` is `é`, index `2` is `😀`, and index `3`
is past the end.

| Method | Result | Behavior |
|---|---|---|
| `len()` | `Int` | Number of Unicode characters |
| `charAt(index)` | `Char?` | Character at `index`, or `.None` for a negative or out-of-range index |
| `codePointAt(index)` | `Int?` | Unicode code point at `index`, or `.None` for a negative or out-of-range index |
| `slice(start, end)` | `Text?` | Characters in `start..end`; `.None` when `start < 0`, `start > end`, or `end > len()` |
| `indexOf(needle)` | `Int?` | Character index of the first occurrence of `needle`, or `.None`; the empty needle returns `.Some(0)` |
| `lastIndexOf(needle)` | `Int?` | Character index of the last occurrence of `needle`, or `.None`; the empty needle returns `.Some(len())` |

`charAt`, `codePointAt`, `slice`, `indexOf` and `lastIndexOf` never panic for
bad indexes. They return `Option` so callers can use `.unwrapOr`, `??`, `match`
or `andThen`. `std.text.charAt(text, index)` has the same result as
`text.charAt(index)`. `std.text.codePoints(text)` has the same result as
`text.codePoints()`.

## `TextBuilder`

`TextBuilder` is a mutable UTF-8 text buffer. It is a value type like the other
collections, so copying a builder copies its current contents. Builders can be
passed as `mut TextBuilder` parameters; mutating calls on an immutable `let`
builder report `M020`.

| Method | Result | Behavior |
|---|---|---|
| `TextBuilder.new()` | `TextBuilder` | Empty builder |
| `append(text)` | `Unit` | Append text; needs a mutable place |
| `appendChar(char)` | `Unit` | Append one `Char`; needs a mutable place |
| `appendLine(text)` | `Unit` | Append text and a newline (`\n`); needs a mutable place |
| `clear()` | `Unit` | Remove all text; needs a mutable place |
| `len()` | `Int` | Number of Unicode characters |
| `isEmpty()` | `Bool` | True when the builder is empty |
| `build()` | `Text` | Return an immutable `Text` copy of the current contents |

`build()` returns a copy: appending after `build()` does not change the text
that was already returned. `TextBuilder` supports `==`, printing (it prints its
contents), `clone()` and JSON encoding as a JSON string. `TextBuilder.new()`
takes no type arguments. Calling `TextBuilder.new` with arguments reports
`T031`; a wrong argument type to `append` reports `T030`.

## UTF-8 encoding and decoding

`Text` is always valid UTF-8, so `encodeUtf8` cannot fail. It returns the same
bytes as `bytes(text)` and `Text.bytes()`. Empty text returns an empty list.

`decodeUtf8` accepts a list or fixed array of `Int` values. All values are
checked in order before UTF-8 validation. Each value must be in `0..=255`; the
bytes must form valid UTF-8. It returns:

- `.Ok(text)` for valid input, including `.Ok("")` for an empty array;
- `.Err(ParseError.Invalid { message: "byte value out of range at index N" })`
  when an item is outside `0..=255`; `N` is the first such index;
- `.Err(ParseError.Invalid { message: "invalid UTF-8 at byte N" })` when the
  bytes are truncated, overlong, a surrogate, a lone continuation byte, or
  above `U+10FFFF`; `N` is the index where the invalid sequence starts.

Invalid input does not panic. Handle the error with `match`, `catch`, or `?` in
a function declared `throws ParseError`.

## Hex, Base64 and code point conversion

`std.text.encodeHex` returns lowercase hexadecimal for the UTF-8 bytes.
`decodeHex` accepts upper and lower case digits, requires an even number of
digits, and validates UTF-8. Bad input returns `.Err(ParseError.Invalid)` with
a message such as `"hex text must have an even number of digits, found 3"` or
`"invalid hexadecimal digit"`.

`encodeBase64` returns padded standard Base64 (`A-Z`, `a-z`, `0-9`, `+`, `/`,
and `=` padding). `decodeBase64` accepts only strict padded canonical Base64:
the length must be a multiple of four, unused padding bits must be zero, and
characters outside the standard alphabet are rejected. The decoded bytes must
be valid UTF-8. Invalid input returns `.Err(ParseError.Invalid)` without
panicking.

`fromCodePoints` accepts `Int[]` or a fixed `Int[N]` and returns
`Result<Text, ParseError>`. Each value must be a valid Unicode scalar value:
negative values, surrogates (`0xD800..=0xDFFF`) and values above `0x10FFFF`
produce `.Err(ParseError.Invalid)`. `codePoints` returns the scalar values as
`Int[]`. Both functions agree with `Text.chars()` on valid text.

## Execution models and errors

The interpreter, bytecode VM, standalone VM, fused executables and WebAssembly
share these implementations. The direct native C backend refuses `std.text`
calls, `TextBuilder` values, and the new Unicode/encoding helpers with `N001`
instead of compiling different behavior.

Wrong argument counts report `T031`. Wrong argument types report `T030`;
`std.text.join` requires a text list or text array as its first argument,
`std.text.decodeUtf8`, `fromCodePoints` and `decodeHex`/`decodeBase64` require
their documented input types, and `std.text.encodeHex` requires `Text`. Text
encoding conversion functions return `Result<Text, ParseError>`. An unknown
`std.text` function reports `T011`; an unknown method on `Text` reports `T032`;
wrong method argument counts report `T031` and types report `T030`. Passing
type arguments to a non-generic text helper reports `T011`.

`decodeUtf8`, `decodeHex`, `decodeBase64` and `fromCodePoints` return
`Result<Text, ParseError>`. Using `?` on one requires `ParseError` in the
function's error set; `catch` handles the error without adding it to the
signature.

## Unicode and limits

`chars`, `codePoints`, `Text.len()`, `TextBuilder.len()` and all text indexes
count Unicode scalar values, not bytes. `bytes` and `encodeUtf8` return UTF-8
bytes. `decodeUtf8` validates UTF-8 and byte values. Case conversion uses the
standard Unicode mappings of the runtime. Normalization, grapheme clusters and Unicode category tables are not
implemented yet. Encodings (UTF-8, UTF-16, hex, Base64, URL), byte/character
distinction (`byteLen`, Unicode-safe `len`, `charAt`, `slice`, `reverse`,
`padStart`/`padEnd`), `TextBuilder.appendInt/appendFloat/appendBool`,
`parseFloat` and the regex engine are implemented. See [regex.md](regex.md)
and [the standard-library roadmap](roadmap/standard-library.md).

## Expanded text and encoding surface

`Text` adds Unicode-safe `byteLen()`, `trimStart()`, `trimEnd()`, `reverse()`,
`repeat(count)`, `padStart(width, fill)`, `padEnd(width, fill)`,
`capitalize()`, `replaceFirst(from, to)`, `stripPrefix(prefix)`,
`stripSuffix(suffix)`, `count(needle)`, `words()`, `isBlank()`, `parseFloat()`
and `iter()` (an `Iterator<Char>`). `charAt`, `slice`, `indexOf` and
`lastIndexOf` count Unicode scalar values; `byteLen`, `bytes` and `encodeUtf8`
count or return UTF-8 bytes.

`TextBuilder` adds `appendInt`, `appendFloat` and `appendBool` alongside
`append`, `appendChar`, `appendLine`, `clear`, `len`, `isEmpty` and `build`;
repeated appends are amortized linear, not quadratic.

Encodings and search helpers in `std.text`:

| Function | Result |
|---|---|
| `std.text.encodeUrl(text)` / `std.text.decodeUrl(text)` | `Text` / `Result<Text, ParseError>` |
| `std.text.encodeUtf16(text)` / `std.text.decodeUtf16(bytes)` | `Int[]` / `Result<Text, ParseError>` |
| `std.text.encodeHexBytes(bytes)` / `std.text.decodeHexBytes(text)` | `Result<Text, ParseError>` / `Result<Int[], ParseError>` |
| `std.text.encodeBase64Bytes(bytes)` / `std.text.decodeBase64Bytes(text)` | `Result<Text, ParseError>` / `Result<Int[], ParseError>` |
| `std.text.contains` / `startsWith` / `endsWith` / `count` / `replaceFirst` / `words` / `isBlank` | pure text helpers |
| `std.text.regexIsValid` and the regex helpers | see [regex.md](regex.md) |

Text-level hex and Base64 helpers return `Result` and reject bad digits,
padding or byte values without panicking. UTF-16 decoding rejects unpaired
surrogates. URL decoding turns `+` into a space and rejects malformed `%`
escapes.
