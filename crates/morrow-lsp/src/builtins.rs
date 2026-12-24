//! Documentation for names that are built into the language or the runtime.
//!
//! These tables feed completion and hover for everything the compiler does not
//! declare in the open file: predeclared functions, built-in types, methods and
//! the `Json`, `List`, `Map` and `Set` constructors.

pub struct FunctionDoc {
    pub name: &'static str,
    pub signature: &'static str,
    pub doc: &'static str,
}

pub struct MethodDoc {
    pub name: &'static str,
    pub signature: &'static str,
    pub doc: &'static str,
}

pub const KEYWORDS: &[&str] = &[
    "alias",
    "as",
    "break",
    "catch",
    "class",
    "comptime",
    "const",
    "constructor",
    "continue",
    "data",
    "defer",
    "distinct",
    "dyn",
    "else",
    "enum",
    "ensures",
    "extend",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "import",
    "in",
    "init",
    "let",
    "loop",
    "match",
    "move",
    "mut",
    "pub",
    "pure",
    "region",
    "requires",
    "return",
    "scope",
    "self",
    "Self",
    "static",
    "throw",
    "throws",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "var",
    "where",
    "while",
    "Unit",
];

pub const ATTRIBUTES: &[(&str, &str)] = &[
    (
        "derive",
        "Ask the compiler to generate trait behaviour: `@derive(Eq, Hash, Json)`.",
    ),
    (
        "deprecated",
        "Mark a declaration as deprecated: `@deprecated(since: \"0.4\", use: \"newName\")`.",
    ),
    (
        "layout",
        "Give a type C memory layout: `@layout(c)`; only valid with an `extern` block.",
    ),
    ("test", "Mark a function as a test that `morrow test` runs."),
    (
        "struct",
        "Mark a product type with declaration-order fields and value semantics: `@struct type Vec2 = { x: Number, y: Number }`.",
    ),
    (
        "cstruct",
        "Mark a C-layout product type, optionally naming the C struct: `@cstruct(\"Vector2\")`. Implies `@struct`; fields must be `Int`, `Float`, `Bool`, `Char` or nested `@cstruct` types. FFI calls are not implemented yet.",
    ),
    (
        "leniency",
        "Select a leniency profile for the annotated scope: `@leniency(\"slight\")`. Profiles are `strict`, `slight`, `lenient`, `dynamic` and `fault-tolerant`.",
    ),
    (
        "implicit_casts",
        "Enable the documented safe widening conversions for the annotated scope; does not weaken bounds, ownership or memory checks.",
    ),
    (
        "dynamic_values",
        "Allow runtime-checked JSON value conversions for the annotated scope.",
    ),
    (
        "recoverable_errors",
        "Treat documented recoverable runtime failures as errors in the annotated scope; never catches panics.",
    ),
    (
        "isolate",
        "Run an expression or block as a recoverable boundary returning a `Result`; never catches panics.",
    ),
    (
        "link",
        "Link a native library for an `extern` block: `@link(\"raylib\")`.",
    ),
];

pub const PREDECLARED: &[FunctionDoc] = &[
    FunctionDoc {
        name: "print",
        signature: "fn print<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to stdout.",
    },
    FunctionDoc {
        name: "eprintln",
        signature: "fn eprintln<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to stderr.",
    },
    FunctionDoc {
        name: "println",
        signature: "fn println<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to stdout. Same as `print`.",
    },
    FunctionDoc {
        name: "writeln",
        signature: "fn writeln<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to stdout. Same as `print`.",
    },
    FunctionDoc {
        name: "write",
        signature: "fn write<T: Display>(value: T) -> Unit",
        doc: "Write `value` to stdout without a newline.",
    },
    FunctionDoc {
        name: "writeLine",
        signature: "fn writeLine<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to stdout. Same as `print`.",
    },
    FunctionDoc {
        name: "eprint",
        signature: "fn eprint<T: Display>(value: T) -> Unit",
        doc: "Write `value` to stderr without a newline.",
    },
    FunctionDoc {
        name: "flush",
        signature: "fn flush() -> Unit",
        doc: "Flush buffered stdout and stderr.",
    },
    FunctionDoc {
        name: "input",
        signature: "fn input(prompt: Text = \"\") -> Text",
        doc: "Write `prompt`, flush stdout, read one line from stdin and strip its line ending. Panics at end of input.",
    },
    FunctionDoc {
        name: "readLine",
        signature: "fn readLine() -> Text?",
        doc: "Read one line from stdin and strip its line ending. Returns `.None` at end of input.",
    },
    FunctionDoc {
        name: "readAll",
        signature: "fn readAll() -> Text",
        doc: "Read all remaining text from stdin. Returns empty text at end of input.",
    },
    FunctionDoc {
        name: "panic",
        signature: "fn panic(message: view Text) -> Never",
        doc: "Abort the program. Record why in the message.",
    },
    FunctionDoc {
        name: "assert",
        signature: "fn assert(condition: Bool, message: view Text)",
        doc: "Panic when `condition` is false.",
    },
];

pub const TYPES: &[(&str, &str)] = &[
    ("Unit", "The empty value and the type of a statement block."),
    ("Never", "The type of an expression that never returns."),
    ("Int", "64-bit signed integer. `Integer` is a built-in alias."),
    ("Float", "64-bit IEEE-754 floating-point number. `Double` is a built-in alias; it is binary floating point, not decimal arithmetic."),
    (
        "Number",
        "Numeric value that keeps its underlying `Int` or `Float` representation. `Int` and `Float` convert to `Number` implicitly in every leniency mode; `as Int` or `as Float` narrows explicitly.",
    ),
    (
        "Double",
        "Built-in alias of `Float` (64-bit IEEE-754). It is binary floating point, not decimal arithmetic.",
    ),
    ("Integer", "Built-in alias of `Int`."),
    ("Boolean", "Built-in alias of `Bool`."),
    ("String", "Built-in alias of `Text`."),
    (
        "Bool",
        "`true` or `false`. The only type allowed in a condition.",
    ),
    ("Char", "One Unicode scalar value."),
    ("Text", "Immutable UTF-8 text."),
    (
        "Bytes",
        "Immutable byte string, used for FFI and binary protocols.",
    ),
    (
        "Range",
        "The value of `a..b` or `a..=b`; use it in a `for` loop.",
    ),
    ("List<T>", "Growable list. `T[]` is the concise spelling."),
    (
        "Map<K, V>",
        "Map from keys to values. `{K: V}` is the concise spelling.",
    ),
    (
        "Set<T>",
        "Set of unique values in insertion order. Equality ignores order.",
    ),
    (
        "Queue<T>",
        "First-in first-out queue. Build with `Queue.new()` and `Queue.of(...)`.",
    ),
    (
        "Stack<T>",
        "Last-in first-out stack. Build with `Stack.new()` and `Stack.of(...)`. `values()` runs bottom to top.",
    ),
    (
        "Deque<T>",
        "Double-ended queue. Build with `Deque.new()` and `Deque.of(...)`.",
    ),
    (
        "TextBuilder",
        "Mutable UTF-8 buffer for joining many text pieces. Build with `TextBuilder.new()` and finish with `build()`.",
    ),
    (
        "Option<T>",
        "A value that may be absent: `.Some(value)` or `.None`. `T?` is the concise spelling.",
    ),
    ("Result<T, E>", "An explicit success or failure value."),
    (
        "Json",
        "A dynamic JSON value. Convert with `Json.decode<T>`.",
    ),
    (
        "Fs",
        "Filesystem capability. `main` receives it; code cannot construct it.",
    ),
    (
        "Net",
        "Network capability. `main` receives it; code cannot construct it.",
    ),
    ("Clock", "Clock capability. Use `nowMillis`."),
    ("Args", "Program arguments passed to `main`."),
    (
        "Assets",
        "Read-only embedded assets from `--asset` and `--assets`.",
    ),
    (
        "Stdin",
        "Standard input capability: `readLine`, `readAll`, `readText`.",
    ),
    (
        "Stdout",
        "Standard output capability: `write`, `writeLine`, `flush`.",
    ),
    (
        "Stderr",
        "Standard error capability: `write`, `writeLine`, `flush`.",
    ),
    (
        "Env",
        "Environment-variable capability: `get`, `getOrElse`, `contains`, `entries`.",
    ),
    (
        "System",
        "Host-system capability: OS name, architecture, paths, current directory and temporary directory.",
    ),
    (
        "Regex",
        "Compiled regular expression. Build with `Regex.new(pattern)` which returns `Result<Regex, ParseError>`.",
    ),
    (
        "File",
        "Open buffered file handle returned by `fs.openRead`, `fs.openWrite` or `fs.openAppend`.",
    ),
    (
        "Iterator<T>",
        "Lazy sequence of `T` values. Build from collections with `.iter()`, `Range.iter()` or `Iterator.of(...)`; adapters return new lazy iterators and consuming methods advance the cursor.",
    ),
    (
        "ArgParser",
        "Mutable command-line argument parser. Build with `ArgParser.new(name, description)`.",
    ),
    (
        "ParsedArgs",
        "Result of `ArgParser.parse`: flags, options, positionals and an optional subcommand with its own parsed arguments.",
    ),
    (
        "ProcessOutput",
        "Captured exit code and output of a child process started with `process.run`.",
    ),
];

/// Functions that start with a type name, such as `Json.parse`.
pub const PATH_FUNCTIONS: &[FunctionDoc] = &[
    FunctionDoc {
        name: "Json.parse",
        signature: "fn Json.parse(text: Text) -> Result<Json, JsonError>",
        doc: "Parse text as JSON.",
    },
    FunctionDoc {
        name: "Json.stringify",
        signature:
            "fn Json.stringify(value: Json, pretty: Bool = false) -> Result<Text, JsonError>",
        doc: "Write a JSON value as text.",
    },
    FunctionDoc {
        name: "Json.encode",
        signature: "fn Json.encode(value: T) -> Result<Text, JsonError>",
        doc: "Encode a Morrow value as JSON text.",
    },
    FunctionDoc {
        name: "Json.decode",
        signature: "fn Json.decode<T>(text: Text) -> Result<T, JsonError>",
        doc: "Decode JSON text into a declared type.",
    },
    FunctionDoc {
        name: "Int.parse",
        signature: "fn Int.parse(text: Text) -> Result<Int, ParseError>",
        doc: "Parse trimmed text as a 64-bit integer.",
    },
    FunctionDoc {
        name: "List.new",
        signature: "fn List.new() -> List<T>",
        doc: "Create an empty list. The element type comes from the binding.",
    },
    FunctionDoc {
        name: "List.of",
        signature: "fn List.of(values: ...T) -> List<T>",
        doc: "Create a list from fixed values.",
    },
    FunctionDoc {
        name: "Map.new",
        signature: "fn Map.new() -> Map<K, V>",
        doc: "Create an empty map. The key and value types come from the binding.",
    },
    FunctionDoc {
        name: "Set.new",
        signature: "fn Set.new() -> Set<T>",
        doc: "Create an empty set. The element type comes from the binding.",
    },
    FunctionDoc {
        name: "Set.of",
        signature: "fn Set.of(values: ...T) -> Set<T>",
        doc: "Create a set from fixed values. Duplicate values are kept once in first-seen order.",
    },
    FunctionDoc {
        name: "Queue.new",
        signature: "fn Queue.new() -> Queue<T>",
        doc: "Create an empty queue. The element type comes from the binding or a type annotation.",
    },
    FunctionDoc {
        name: "Queue.of",
        signature: "fn Queue.of(values: ...T) -> Queue<T>",
        doc: "Create a queue with the values in order, front first.",
    },
    FunctionDoc {
        name: "Stack.new",
        signature: "fn Stack.new() -> Stack<T>",
        doc: "Create an empty stack. The element type comes from the binding or a type annotation.",
    },
    FunctionDoc {
        name: "Stack.of",
        signature: "fn Stack.of(values: ...T) -> Stack<T>",
        doc: "Create a stack from bottom to top; the last value is on top.",
    },
    FunctionDoc {
        name: "Deque.new",
        signature: "fn Deque.new() -> Deque<T>",
        doc: "Create an empty deque. The element type comes from the binding or a type annotation.",
    },
    FunctionDoc {
        name: "Deque.of",
        signature: "fn Deque.of(values: ...T) -> Deque<T>",
        doc: "Create a deque from front to back.",
    },
    FunctionDoc {
        name: "TextBuilder.new",
        signature: "fn TextBuilder.new() -> TextBuilder",
        doc: "Create an empty mutable text buffer.",
    },
    FunctionDoc {
        name: "std.math.abs",
        signature: "fn std.math.abs<T: Int|Float>(value: T) -> T",
        doc: "Absolute value. Keeps the argument type.",
    },
    FunctionDoc {
        name: "std.math.min",
        signature: "fn std.math.min<T: Int|Float>(a: T, b: T) -> T",
        doc: "Smaller of two values of the same numeric type.",
    },
    FunctionDoc {
        name: "std.math.max",
        signature: "fn std.math.max<T: Int|Float>(a: T, b: T) -> T",
        doc: "Larger of two values of the same numeric type.",
    },
    FunctionDoc {
        name: "std.math.clamp",
        signature: "fn std.math.clamp<T: Int|Float>(value: T, min: T, max: T) -> T",
        doc: "Limit a value to the inclusive range `min..max`.",
    },
    FunctionDoc {
        name: "std.math.sqrt",
        signature: "fn std.math.sqrt(x: Float) -> Float",
        doc: "Square root.",
    },
    FunctionDoc {
        name: "std.math.cbrt",
        signature: "fn std.math.cbrt(x: Float) -> Float",
        doc: "Cube root.",
    },
    FunctionDoc {
        name: "std.math.pow",
        signature: "fn std.math.pow(base: Float, exponent: Float) -> Float",
        doc: "Raise `base` to `exponent`.",
    },
    FunctionDoc {
        name: "std.math.exp",
        signature: "fn std.math.exp(x: Float) -> Float",
        doc: "`e` raised to `x`.",
    },
    FunctionDoc {
        name: "std.math.ln",
        signature: "fn std.math.ln(x: Float) -> Float",
        doc: "Natural logarithm.",
    },
    FunctionDoc {
        name: "std.math.log2",
        signature: "fn std.math.log2(x: Float) -> Float",
        doc: "Base-2 logarithm.",
    },
    FunctionDoc {
        name: "std.math.log10",
        signature: "fn std.math.log10(x: Float) -> Float",
        doc: "Base-10 logarithm.",
    },
    FunctionDoc {
        name: "std.math.sin",
        signature: "fn std.math.sin(x: Float) -> Float",
        doc: "Sine of an angle in radians.",
    },
    FunctionDoc {
        name: "std.math.cos",
        signature: "fn std.math.cos(x: Float) -> Float",
        doc: "Cosine of an angle in radians.",
    },
    FunctionDoc {
        name: "std.math.tan",
        signature: "fn std.math.tan(x: Float) -> Float",
        doc: "Tangent of an angle in radians.",
    },
    FunctionDoc {
        name: "std.math.asin",
        signature: "fn std.math.asin(x: Float) -> Float",
        doc: "Inverse sine in radians.",
    },
    FunctionDoc {
        name: "std.math.acos",
        signature: "fn std.math.acos(x: Float) -> Float",
        doc: "Inverse cosine in radians.",
    },
    FunctionDoc {
        name: "std.math.atan",
        signature: "fn std.math.atan(x: Float) -> Float",
        doc: "Inverse tangent in radians.",
    },
    FunctionDoc {
        name: "std.math.atan2",
        signature: "fn std.math.atan2(y: Float, x: Float) -> Float",
        doc: "Angle in radians from the positive x axis to point `(x, y)`.",
    },
    FunctionDoc {
        name: "std.math.sinh",
        signature: "fn std.math.sinh(x: Float) -> Float",
        doc: "Hyperbolic sine.",
    },
    FunctionDoc {
        name: "std.math.cosh",
        signature: "fn std.math.cosh(x: Float) -> Float",
        doc: "Hyperbolic cosine.",
    },
    FunctionDoc {
        name: "std.math.tanh",
        signature: "fn std.math.tanh(x: Float) -> Float",
        doc: "Hyperbolic tangent.",
    },
    FunctionDoc {
        name: "std.math.floor",
        signature: "fn std.math.floor(x: Float) -> Float",
        doc: "Round down to an integer-valued Float.",
    },
    FunctionDoc {
        name: "std.math.ceil",
        signature: "fn std.math.ceil(x: Float) -> Float",
        doc: "Round up to an integer-valued Float.",
    },
    FunctionDoc {
        name: "std.math.round",
        signature: "fn std.math.round(x: Float) -> Float",
        doc: "Round to the nearest integer-valued Float; halves round away from zero.",
    },
    FunctionDoc {
        name: "std.math.trunc",
        signature: "fn std.math.trunc(x: Float) -> Float",
        doc: "Drop the fractional part and keep the sign.",
    },
    FunctionDoc {
        name: "std.math.hypot",
        signature: "fn std.math.hypot(x: Float, y: Float) -> Float",
        doc: "Euclidean distance `sqrt(x*x + y*y)`.",
    },
    FunctionDoc {
        name: "std.math.sign",
        signature: "fn std.math.sign(x: Float) -> Float",
        doc: "`-1.0`, `0.0` or `1.0` for the sign of `x`; preserves NaN and signed zero.",
    },
    FunctionDoc {
        name: "std.math.lerp",
        signature: "fn std.math.lerp(a: Float, b: Float, t: Float) -> Float",
        doc: "Linear interpolation between `a` and `b` by `t`.",
    },
    FunctionDoc {
        name: "std.math.inverseLerp",
        signature: "fn std.math.inverseLerp(a: Float, b: Float, value: Float) -> Float",
        doc: "Inverse of `lerp`: position of `value` between `a` and `b`. Returns 0 when `a == b`.",
    },
    FunctionDoc {
        name: "std.math.remap",
        signature: "fn std.math.remap(value: Float, inMin: Float, inMax: Float, outMin: Float, outMax: Float) -> Float",
        doc: "Map a value from one interval to another.",
    },
    FunctionDoc {
        name: "std.math.smoothstep",
        signature: "fn std.math.smoothstep(edge0: Float, edge1: Float, x: Float) -> Float",
        doc: "Smooth Hermite interpolation from 0 to 1 between `edge0` and `edge1`.",
    },
    FunctionDoc {
        name: "std.math.degrees",
        signature: "fn std.math.degrees(radians: Float) -> Float",
        doc: "Convert radians to degrees.",
    },
    FunctionDoc {
        name: "std.math.radians",
        signature: "fn std.math.radians(degrees: Float) -> Float",
        doc: "Convert degrees to radians.",
    },
    FunctionDoc {
        name: "std.math.isNaN",
        signature: "fn std.math.isNaN(x: Float) -> Bool",
        doc: "True when `x` is NaN.",
    },
    FunctionDoc {
        name: "std.math.isInfinite",
        signature: "fn std.math.isInfinite(x: Float) -> Bool",
        doc: "True when `x` is positive or negative infinity.",
    },
    FunctionDoc {
        name: "std.math.gcd",
        signature: "fn std.math.gcd(a: Int, b: Int) -> Int",
        doc: "Greatest common divisor; the result is non-negative.",
    },
    FunctionDoc {
        name: "std.math.lcm",
        signature: "fn std.math.lcm(a: Int, b: Int) -> Int",
        doc: "Least common multiple; returns 0 when either argument is 0.",
    },
    FunctionDoc {
        name: "std.math.isPrime",
        signature: "fn std.math.isPrime(n: Int) -> Bool",
        doc: "True when `n` is a prime integer.",
    },
    FunctionDoc {
        name: "std.math.factorial",
        signature: "fn std.math.factorial(n: Int) -> Int",
        doc: "Factorial for `n` in `0..20`; panics outside that range.",
    },
    FunctionDoc {
        name: "std.math.seed",
        signature: "fn std.math.seed(seed: Int) -> Unit",
        doc: "Reset the random generator to a seed. Each run starts from a fresh seed; the same seed reproduces a sequence. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.random",
        signature: "fn std.math.random() -> Float",
        doc: "Random Float in `[0, 1)`. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.randomRange",
        signature: "fn std.math.randomRange(min: Float, max: Float) -> Float",
        doc: "Random Float in `[min, max)`. Panics when `min > max`. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.randomInt",
        signature: "fn std.math.randomInt(min: Int, max: Int) -> Int",
        doc: "Random Int in inclusive `min..=max`. Panics when `min > max`. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.randomBool",
        signature: "fn std.math.randomBool() -> Bool",
        doc: "Random Bool. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.randomGaussian",
        signature: "fn std.math.randomGaussian() -> Float",
        doc: "Random Float with mean 0 and standard deviation 1. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.randomNormal",
        signature: "fn std.math.randomNormal(mean: Float, stddev: Float) -> Float",
        doc: "Random Float with the given mean and standard deviation. Not allowed in `pure` functions.",
    },
    FunctionDoc {
        name: "std.math.noise",
        signature: "fn std.math.noise(x: Float) -> Float",
        doc: "Smooth deterministic 1D value noise in `[0, 1]`.",
    },
    FunctionDoc {
        name: "std.math.noise2",
        signature: "fn std.math.noise2(x: Float, y: Float) -> Float",
        doc: "Smooth deterministic 2D value noise in `[0, 1]`.",
    },
    FunctionDoc {
        name: "std.math.perlin",
        signature: "fn std.math.perlin(x: Float) -> Float",
        doc: "Deterministic 1D gradient noise, about `[-1, 1]`.",
    },
    FunctionDoc {
        name: "std.math.perlin2",
        signature: "fn std.math.perlin2(x: Float, y: Float) -> Float",
        doc: "Deterministic 2D gradient noise, about `[-1, 1]`.",
    },
    FunctionDoc {
        name: "std.math.fbm",
        signature: "fn std.math.fbm(x: Float, y: Float, octaves: Int = 4) -> Float",
        doc: "Fractal 2D value noise from 1 to 16 octaves (default 4).",
    },
    FunctionDoc {
        name: "std.math.fbm1",
        signature: "fn std.math.fbm1(x: Float, octaves: Int = 4) -> Float",
        doc: "Fractal 1D value noise from 1 to 16 octaves (default 4).",
    },
    FunctionDoc {
        name: "std.text.trim",
        signature: "fn std.text.trim(text: Text) -> Text",
        doc: "Remove leading and trailing Unicode whitespace.",
    },
    FunctionDoc {
        name: "std.text.toLower",
        signature: "fn std.text.toLower(text: Text) -> Text",
        doc: "Convert text to lowercase.",
    },
    FunctionDoc {
        name: "std.text.toUpper",
        signature: "fn std.text.toUpper(text: Text) -> Text",
        doc: "Convert text to uppercase.",
    },
    FunctionDoc {
        name: "std.text.split",
        signature: "fn std.text.split(text: Text, separator: Text) -> Text[]",
        doc: "Split text on every occurrence of `separator`.",
    },
    FunctionDoc {
        name: "std.text.splitWhitespace",
        signature: "fn std.text.splitWhitespace(text: Text) -> Text[]",
        doc: "Split text on runs of Unicode whitespace, dropping empty parts.",
    },
    FunctionDoc {
        name: "std.text.join",
        signature: "fn std.text.join(items: Text[], separator: Text) -> Text",
        doc: "Join text items with `separator` between each item.",
    },
    FunctionDoc {
        name: "std.text.contains",
        signature: "fn std.text.contains(text: Text, needle: Text) -> Bool",
        doc: "True when `text` contains `needle`.",
    },
    FunctionDoc {
        name: "std.text.startsWith",
        signature: "fn std.text.startsWith(text: Text, prefix: Text) -> Bool",
        doc: "True when `text` starts with `prefix`.",
    },
    FunctionDoc {
        name: "std.text.endsWith",
        signature: "fn std.text.endsWith(text: Text, suffix: Text) -> Bool",
        doc: "True when `text` ends with `suffix`.",
    },
    FunctionDoc {
        name: "std.text.replace",
        signature: "fn std.text.replace(text: Text, from: Text, to: Text) -> Text",
        doc: "Replace every occurrence of `from` with `to`.",
    },
    FunctionDoc {
        name: "std.text.chars",
        signature: "fn std.text.chars(text: Text) -> Char[]",
        doc: "Return the Unicode scalar values of `text`.",
    },
    FunctionDoc {
        name: "std.text.lines",
        signature: "fn std.text.lines(text: Text) -> Text[]",
        doc: "Split text into lines on `\\n` or `\\r\\n`.",
    },
    FunctionDoc {
        name: "std.text.bytes",
        signature: "fn std.text.bytes(text: Text) -> Int[]",
        doc: "Return the UTF-8 bytes of `text` as integers from 0 to 255.",
    },
    FunctionDoc {
        name: "std.text.encodeUtf8",
        signature: "fn std.text.encodeUtf8(text: Text) -> Int[]",
        doc: "Encode `text` as UTF-8 bytes as integers from 0 to 255. Same result as `std.text.bytes`.",
    },
    FunctionDoc {
        name: "std.text.decodeUtf8",
        signature: "fn std.text.decodeUtf8(bytes: Int[]) -> Result<Text, ParseError>",
        doc: "Decode UTF-8 bytes (each 0 to 255) to `Text`. Returns `.Err(ParseError.Invalid { message })` for an out-of-range value or invalid UTF-8.",
    },
    FunctionDoc {
        name: "std.text.repeat",
        signature: "fn std.text.repeat(text: Text, count: Int) -> Text",
        doc: "Repeat `text` `count` times. A negative count panics; zero returns empty text.",
    },
    FunctionDoc {
        name: "std.text.encodeHex",
        signature: "fn std.text.encodeHex(text: Text) -> Text",
        doc: "Encode the UTF-8 bytes of `text` as lowercase hexadecimal.",
    },
    FunctionDoc {
        name: "std.text.decodeHex",
        signature: "fn std.text.decodeHex(text: Text) -> Result<Text, ParseError>",
        doc: "Decode hexadecimal text to UTF-8 text. Accepts upper and lower case digits; returns `.Err(ParseError.Invalid)` for odd length, bad digits, or invalid UTF-8.",
    },
    FunctionDoc {
        name: "std.text.encodeBase64",
        signature: "fn std.text.encodeBase64(text: Text) -> Text",
        doc: "Encode the UTF-8 bytes of `text` as padded standard Base64.",
    },
    FunctionDoc {
        name: "std.text.decodeBase64",
        signature: "fn std.text.decodeBase64(text: Text) -> Result<Text, ParseError>",
        doc: "Decode strict padded standard Base64 to UTF-8 text. Returns `.Err(ParseError.Invalid)` for bad length, characters, padding, or invalid UTF-8.",
    },
    FunctionDoc {
        name: "std.text.codePoints",
        signature: "fn std.text.codePoints(text: Text) -> Int[]",
        doc: "Return the Unicode code points of `text` as integers.",
    },
    FunctionDoc {
        name: "std.text.fromCodePoints",
        signature: "fn std.text.fromCodePoints(codes: Int[]) -> Result<Text, ParseError>",
        doc: "Build text from Unicode scalar values. Returns `.Err(ParseError.Invalid)` for a surrogate or an out-of-range value.",
    },
    FunctionDoc {
        name: "std.text.charAt",
        signature: "fn std.text.charAt(text: Text, index: Int) -> Char?",
        doc: "Character at a Unicode character index, or `.None` when out of bounds.",
    },
    FunctionDoc {
        name: "Regex.new",
        signature: "fn Regex.new(pattern: Text) -> Result<Regex, ParseError>",
        doc: "Compile a regular expression. Supports literals, `.`, classes, `\\d`/`\\w`/`\\s`, groups, alternation, `*`, `+`, `?` and `{m,n}` quantifiers.",
    },
    FunctionDoc {
        name: "ArgParser.new",
        signature: "fn ArgParser.new(name: Text, description: Text) -> ArgParser",
        doc: "Create a mutable command-line argument parser.",
    },
    FunctionDoc {
        name: "Float.parse",
        signature: "fn Float.parse(text: Text) -> Result<Float, ParseError>",
        doc: "Parse trimmed text as a 64-bit floating-point number.",
    },
    FunctionDoc {
        name: "Bool.parse",
        signature: "fn Bool.parse(text: Text) -> Result<Bool, ParseError>",
        doc: "Parse trimmed `true` or `false` text, ignoring case.",
    },
    FunctionDoc {
        name: "Json.isValid",
        signature: "fn Json.isValid(text: Text) -> Bool",
        doc: "True when `text` is valid JSON.",
    },
    FunctionDoc {
        name: "Iterator.new",
        signature: "fn Iterator.new() -> Iterator<T>",
        doc: "Create an empty lazy iterator. The element type comes from the binding.",
    },
    FunctionDoc {
        name: "Iterator.of",
        signature: "fn Iterator.of(values: ...T) -> Iterator<T>",
        doc: "Create a lazy iterator over the given values.",
    },
    FunctionDoc {
        name: "std.core.toText",
        signature: "fn std.core.toText(value: T) -> Text",
        doc: "Render any value as display text.",
    },
    FunctionDoc {
        name: "std.core.typeName",
        signature: "fn std.core.typeName(value: T) -> Text",
        doc: "Runtime type name of a value.",
    },
    FunctionDoc {
        name: "std.core.identity",
        signature: "fn std.core.identity<T>(value: T) -> T",
        doc: "Return the value unchanged.",
    },
    FunctionDoc {
        name: "std.core.compare",
        signature: "fn std.core.compare(a: T, b: T) -> Int",
        doc: "Order two values: `-1` when `a < b`, `0` when equal, `1` when `a > b`.",
    },
    FunctionDoc {
        name: "std.collections.zip",
        signature: "fn std.collections.zip<A, B>(a: List<A>, b: List<B>) -> List<(A, B)>",
        doc: "Pair items from two lists up to the shorter length.",
    },
    FunctionDoc {
        name: "std.collections.enumerate",
        signature: "fn std.collections.enumerate<T>(items: List<T>) -> List<(Int, T)>",
        doc: "Pair each item with its zero-based index.",
    },
    FunctionDoc {
        name: "std.collections.flatten",
        signature: "fn std.collections.flatten<T>(items: List<List<T>>) -> List<T>",
        doc: "Concatenate a list of lists into one list.",
    },
    FunctionDoc {
        name: "std.collections.unique",
        signature: "fn std.collections.unique<T>(items: List<T>) -> List<T>",
        doc: "Remove duplicate values, keeping first-seen order.",
    },
    FunctionDoc {
        name: "std.collections.groupBy",
        signature: "fn std.collections.groupBy<T, K>(items: List<T>, key: fn(T) -> K) -> Map<K, List<T>>",
        doc: "Group items by the key returned by `key`.",
    },
    FunctionDoc {
        name: "std.collections.partition",
        signature: "fn std.collections.partition<T>(items: List<T>, keep: fn(T) -> Bool) -> (List<T>, List<T>)",
        doc: "Split items into those matching `keep` and the rest.",
    },
    FunctionDoc {
        name: "std.collections.binarySearch",
        signature: "fn std.collections.binarySearch<T>(items: List<T>, value: T) -> Int?",
        doc: "Find `value` in a sorted list; returns its index or `.None`.",
    },
    FunctionDoc {
        name: "std.collections.sort",
        signature: "fn std.collections.sort<T>(items: List<T>) -> List<T>",
        doc: "Return a sorted copy of the list.",
    },
    FunctionDoc {
        name: "std.collections.sortBy",
        signature: "fn std.collections.sortBy<T, K>(items: List<T>, key: fn(T) -> K) -> List<T>",
        doc: "Return a copy sorted by the key returned by `key`.",
    },
    FunctionDoc {
        name: "std.collections.reverse",
        signature: "fn std.collections.reverse<T>(items: List<T>) -> List<T>",
        doc: "Return a reversed copy of the list.",
    },
    FunctionDoc {
        name: "std.collections.intersperse",
        signature: "fn std.collections.intersperse<T>(items: List<T>, separator: T) -> List<T>",
        doc: "Place `separator` between adjacent items.",
    },
    FunctionDoc {
        name: "std.data.parseCsv",
        signature: "fn std.data.parseCsv(text: Text) -> Result<List<List<Text>>, ParseError>",
        doc: "Parse comma-separated text with quote handling into rows.",
    },
    FunctionDoc {
        name: "std.data.parseCsvWith",
        signature: "fn std.data.parseCsvWith(text: Text, delimiter: Text) -> Result<List<List<Text>>, ParseError>",
        doc: "Parse delimited text with a one-character delimiter.",
    },
    FunctionDoc {
        name: "std.data.formatCsv",
        signature: "fn std.data.formatCsv(rows: List<List<Text>>) -> Text",
        doc: "Format rows as comma-separated text, quoting fields when needed.",
    },
    FunctionDoc {
        name: "std.data.formatCsvWith",
        signature: "fn std.data.formatCsvWith(rows: List<List<Text>>, delimiter: Text) -> Text",
        doc: "Format rows with a one-character delimiter.",
    },
    FunctionDoc {
        name: "std.data.parseToml",
        signature: "fn std.data.parseToml(text: Text) -> Result<Json, ParseError>",
        doc: "Parse TOML text into a JSON-like value tree.",
    },
    FunctionDoc {
        name: "std.data.formatToml",
        signature: "fn std.data.formatToml(value: T) -> Result<Text, ParseError>",
        doc: "Format a value as TOML text.",
    },
    FunctionDoc {
        name: "std.data.parseXml",
        signature: "fn std.data.parseXml(text: Text) -> Result<Json, ParseError>",
        doc: "Parse XML into `{tag, attributes, children, text}` objects.",
    },
    FunctionDoc {
        name: "std.data.formatXml",
        signature: "fn std.data.formatXml(value: Json) -> Result<Text, ParseError>",
        doc: "Format an XML tree object as indented XML text.",
    },
    FunctionDoc {
        name: "std.fs.join",
        signature: "fn std.fs.join(base: Text, child: Text) -> Text",
        doc: "Join two path parts with the platform separator.",
    },
    FunctionDoc {
        name: "std.fs.separator",
        signature: "fn std.fs.separator() -> Text",
        doc: "The platform path separator.",
    },
    FunctionDoc {
        name: "std.fs.parent",
        signature: "fn std.fs.parent(path: Text) -> Text?",
        doc: "Parent directory of a path, or `.None` when there is none.",
    },
    FunctionDoc {
        name: "std.fs.fileName",
        signature: "fn std.fs.fileName(path: Text) -> Text?",
        doc: "Final path component, or `.None`.",
    },
    FunctionDoc {
        name: "std.fs.fileStem",
        signature: "fn std.fs.fileStem(path: Text) -> Text?",
        doc: "File name without its final extension, or `.None`.",
    },
    FunctionDoc {
        name: "std.fs.extension",
        signature: "fn std.fs.extension(path: Text) -> Text?",
        doc: "Final extension without the dot, or `.None`.",
    },
    FunctionDoc {
        name: "std.fs.isAbsolute",
        signature: "fn std.fs.isAbsolute(path: Text) -> Bool",
        doc: "True when the path is absolute.",
    },
    FunctionDoc {
        name: "std.fs.normalize",
        signature: "fn std.fs.normalize(path: Text) -> Text",
        doc: "Remove `.` and `..` components and duplicate separators.",
    },
    FunctionDoc {
        name: "std.fs.resolve",
        signature: "fn std.fs.resolve(base: Text, path: Text) -> Text",
        doc: "Resolve `path` against `base` and normalize the result.",
    },
    FunctionDoc {
        name: "std.fs.components",
        signature: "fn std.fs.components(path: Text) -> List<Text>",
        doc: "Split a path into its components.",
    },
    FunctionDoc {
        name: "std.time.formatIso",
        signature: "fn std.time.formatIso(millis: Int) -> Text",
        doc: "Format Unix milliseconds as an ISO-8601 UTC timestamp.",
    },
    FunctionDoc {
        name: "std.time.parseIso",
        signature: "fn std.time.parseIso(text: Text) -> Result<Int, ParseError>",
        doc: "Parse an ISO-8601 UTC timestamp to Unix milliseconds.",
    },
    FunctionDoc {
        name: "std.time.formatDuration",
        signature: "fn std.time.formatDuration(millis: Int) -> Text",
        doc: "Format a duration in milliseconds using d, h, m, s and ms units.",
    },
    FunctionDoc {
        name: "std.time.year",
        signature: "fn std.time.year(millis: Int) -> Int",
        doc: "UTC year of a Unix-millisecond timestamp (also month, day, hour, minute, second, millisecond, weekday, dayOfYear).",
    },
    FunctionDoc {
        name: "std.time.isLeapYear",
        signature: "fn std.time.isLeapYear(year: Int) -> Bool",
        doc: "True for a leap year in the proleptic Gregorian calendar.",
    },
    FunctionDoc {
        name: "std.time.daysInMonth",
        signature: "fn std.time.daysInMonth(year: Int, month: Int) -> Int",
        doc: "Number of days in a month (1 to 12).",
    },
    FunctionDoc {
        name: "std.time.startOfDay",
        signature: "fn std.time.startOfDay(millis: Int) -> Int",
        doc: "Unix milliseconds at 00:00:00 UTC of the timestamp's day.",
    },
    FunctionDoc {
        name: "std.time.fromParts",
        signature: "fn std.time.fromParts(year: Int, month: Int, day: Int, hour: Int, minute: Int, second: Int) -> Result<Int, ParseError>",
        doc: "Build UTC Unix milliseconds from calendar and clock fields.",
    },
    FunctionDoc {
        name: "std.sys.osName",
        signature: "fn std.sys.osName() -> Text",
        doc: "Operating-system name such as `linux`, `macos` or `windows` (also arch, family, pathSeparator, lineSeparator).",
    },
    FunctionDoc {
        name: "std.cli.bold",
        signature: "fn std.cli.bold(text: Text) -> Text",
        doc: "Wrap text in an ANSI style escape (also dim, underline, red, green, yellow, blue, magenta, cyan, white, gray).",
    },
    FunctionDoc {
        name: "std.cli.colorEnabled",
        signature: "fn std.cli.colorEnabled() -> Bool",
        doc: "True when terminal color output is appropriate.",
    },
    FunctionDoc {
        name: "std.cli.table",
        signature: "fn std.cli.table(headers: List<Text>, rows: List<List<Text>>) -> Text",
        doc: "Render aligned columns as a text table.",
    },
    FunctionDoc {
        name: "std.cli.progressBar",
        signature: "fn std.cli.progressBar(label: Text, done: Int, total: Int, width: Int) -> Text",
        doc: "Render a one-line progress bar with percentage and counts.",
    },
    FunctionDoc {
        name: "std.cli.spinner",
        signature: "fn std.cli.spinner(frame: Int, label: Text) -> Text",
        doc: "Render one frame of a text spinner with a label.",
    },
    FunctionDoc {
        name: "std.cli.clearLine",
        signature: "fn std.cli.clearLine() -> Text",
        doc: "ANSI clear-line escape (also clearScreen, cursorUp, cursorDown, cursorToColumn).",
    },
    FunctionDoc {
        name: "std.cli.confirm",
        signature: "fn std.cli.confirm(prompt: Text, defaultYes: Bool) -> Bool",
        doc: "Ask a yes/no question on stdout and read the answer from stdin; an empty answer or end of input uses the default.",
    },
    FunctionDoc {
        name: "std.cli.select",
        signature: "fn std.cli.select(title: Text, options: List<Text>) -> Int?",
        doc: "Show a numbered menu and return the zero-based chosen index, or `.None` for an invalid answer or end of input.",
    },
    FunctionDoc {
        name: "std.math.log",
        signature: "fn std.math.log(value: Float, base: Float) -> Float",
        doc: "Logarithm of `value` in `base`.",
    },
    FunctionDoc {
        name: "std.math.fract",
        signature: "fn std.math.fract(value: Float) -> Float",
        doc: "Fractional part of a float.",
    },
    FunctionDoc {
        name: "std.math.wrap",
        signature: "fn std.math.wrap(value: Float, min: Float, max: Float) -> Float",
        doc: "Wrap a value into the half-open range `[min, max)`.",
    },
    FunctionDoc {
        name: "std.math.roundTo",
    signature: "fn std.math.roundTo(value: Float, digits: Int) -> Float",
        doc: "Round to a number of decimal places from -15 to 15.",
    },
    FunctionDoc {
        name: "std.math.approxEqual",
        signature: "fn std.math.approxEqual(a: Float, b: Float, epsilon: Float) -> Bool",
        doc: "True when the absolute difference is at most `epsilon`.",
    },
    FunctionDoc {
        name: "std.math.moveTowards",
        signature: "fn std.math.moveTowards(current: Float, target: Float, maxDelta: Float) -> Float",
        doc: "Move `current` toward `target` by at most `maxDelta`.",
    },
    FunctionDoc {
        name: "std.math.shuffle",
        signature: "fn std.math.shuffle<T>(items: List<T>) -> List<T>",
        doc: "Return a randomly shuffled copy using the math RNG.",
    },
    FunctionDoc {
        name: "std.math.randomChoice",
        signature: "fn std.math.randomChoice<T>(items: List<T>) -> T?",
        doc: "Pick a random element, or `.None` when the list is empty.",
    },
    FunctionDoc {
        name: "std.text.encodeUrl",
        signature: "fn std.text.encodeUrl(text: Text) -> Text",
        doc: "Percent-encode text for URLs (also decodeUrl).",
    },
    FunctionDoc {
        name: "std.text.encodeUtf16",
        signature: "fn std.text.encodeUtf16(text: Text) -> Int[]",
        doc: "Encode text as UTF-16 code units (also decodeUtf16).",
    },
    FunctionDoc {
        name: "std.text.encodeHexBytes",
        signature: "fn std.text.encodeHexBytes(bytes: Int[]) -> Result<Text, ParseError>",
        doc: "Encode byte values as lowercase hex (also decodeHexBytes, encodeBase64Bytes, decodeBase64Bytes).",
    },
    FunctionDoc {
        name: "std.text.regexIsValid",
        signature: "fn std.text.regexIsValid(pattern: Text) -> Bool",
        doc: "True when the pattern compiles.",
    },
    FunctionDoc {
        name: "std.text.regexMatch",
        signature: "fn std.text.regexMatch(text: Text, pattern: Text) -> Result<Bool, ParseError>",
        doc: "True when the pattern matches anywhere in `text`.",
    },
    FunctionDoc {
        name: "std.text.regexFind",
        signature: "fn std.text.regexFind(text: Text, pattern: Text) -> Result<Text?, ParseError>",
        doc: "First regex match as text, or `.None`.",
    },
    FunctionDoc {
        name: "std.text.regexFindAll",
        signature: "fn std.text.regexFindAll(text: Text, pattern: Text) -> Result<List<Text>, ParseError>",
        doc: "All non-overlapping regex matches as text.",
    },
    FunctionDoc {
        name: "std.text.regexReplace",
    signature: "fn std.text.regexReplace(text: Text, pattern: Text, replacement: Text) -> Result<Text, ParseError>",
        doc: "Replace every match; `$0` to `$9` insert capture groups and `$$` is a literal dollar sign.",
    },
    FunctionDoc {
        name: "std.text.regexSplit",
        signature: "fn std.text.regexSplit(text: Text, pattern: Text) -> Result<List<Text>, ParseError>",
        doc: "Split text on regex matches.",
    },
    FunctionDoc {
        name: "std.io.ask",
        signature: "fn ask(prompt: Text = \"\") -> Text",
        doc: "Write `prompt`, read one line from stdin and strip its line ending. Returns empty text at end of input.",
    },
    FunctionDoc {
        name: "std.io.readInt",
        signature: "fn readInt(prompt: Text = \"\") -> Result<Int, ParseError>",
        doc: "Write `prompt` and parse one line of stdin as an integer.",
    },
    FunctionDoc {
        name: "std.crypto.sha256",
        signature: "fn std.crypto.sha256(text: Text) -> Text",
        doc: "Lower-case hexadecimal SHA-256 digest of the UTF-8 text.",
    },
    FunctionDoc {
        name: "std.crypto.sha512",
        signature: "fn std.crypto.sha512(text: Text) -> Text",
        doc: "Lower-case hexadecimal SHA-512 digest of the UTF-8 text.",
    },
    FunctionDoc {
        name: "std.crypto.hmacSha256",
        signature: "fn std.crypto.hmacSha256(key: Text, message: Text) -> Text",
        doc: "Hexadecimal HMAC-SHA-256 of the message with the key.",
    },
    FunctionDoc {
        name: "std.crypto.crc32Text",
        signature: "fn std.crypto.crc32Text(text: Text) -> Int",
        doc: "CRC-32 checksum of the UTF-8 text as an unsigned 32-bit value.",
    },
    FunctionDoc {
        name: "std.crypto.hexEncode",
        signature: "fn std.crypto.hexEncode(text: Text) -> Text",
        doc: "Encode the UTF-8 bytes as lower-case hexadecimal.",
    },
    FunctionDoc {
        name: "std.crypto.constantTimeEquals",
        signature: "fn std.crypto.constantTimeEquals(a: Text, b: Text) -> Bool",
        doc: "Compare two texts without stopping at the first difference.",
    },
    FunctionDoc {
        name: "std.text.normalizeNfc",
        signature: "fn std.text.normalizeNfc(text: Text) -> Text",
        doc: "Normalize text to Unicode NFC.",
    },
    FunctionDoc {
        name: "std.text.normalizeNfd",
        signature: "fn std.text.normalizeNfd(text: Text) -> Text",
        doc: "Normalize text to Unicode NFD.",
    },
    FunctionDoc {
        name: "std.text.stripAccents",
        signature: "fn std.text.stripAccents(text: Text) -> Text",
        doc: "Remove combining accents after NFD normalization.",
    },
    FunctionDoc {
        name: "std.text.isDigit",
        signature: "fn std.text.isDigit(ch: Char) -> Bool",
        doc: "True when the character is a Unicode decimal digit.",
    },
    FunctionDoc {
        name: "std.text.encodeUtf16Le",
        signature: "fn std.text.encodeUtf16Le(text: Text) -> List<Int>",
        doc: "Encode text as UTF-16 little-endian code units.",
    },
    FunctionDoc {
        name: "std.text.encodeUtf32Le",
        signature: "fn std.text.encodeUtf32Le(text: Text) -> List<Int>",
        doc: "Encode text as UTF-32 little-endian code units.",
    },
    FunctionDoc {
        name: "std.text.decodeUtf32Le",
        signature: "fn std.text.decodeUtf32Le(bytes: List<Int>) -> Result<Text, ParseError>",
        doc: "Decode UTF-32 little-endian code units as text.",
    },
    FunctionDoc {
        name: "std.data.parseJsonLines",
        signature: "fn std.data.parseJsonLines(text: Text) -> Result<List<Json>, JsonError>",
        doc: "Parse one JSON value per non-empty line.",
    },
    FunctionDoc {
        name: "std.data.xmlEscape",
        signature: "fn std.data.xmlEscape(text: Text) -> Text",
        doc: "Escape XML markup characters in text.",
    },
    FunctionDoc {
        name: "std.data.writeCsvRow",
        signature: "fn std.data.writeCsvRow(fields: List<Text>) -> Text",
        doc: "Format one CSV row with quoting when needed.",
    },
    FunctionDoc {
        name: "std.data.serialize",
        signature: "fn std.data.serialize<T: Serializable>(value: view T) -> Json",
        doc: "Serialize a value through its `toJson` trait method.",
    },
    FunctionDoc {
        name: "std.data.deserialize",
        signature: "fn std.data.deserialize<T: Serializable>(json: Json) -> Result<T, JsonError>",
        doc: "Decode JSON into a concrete type using its fields.",
    },
    FunctionDoc {
        name: "std.concurrent.channel",
        signature: "fn std.concurrent.channel<T>() -> Channel<T>",
        doc: "Create a FIFO channel for cooperative tasks.",
    },
    FunctionDoc {
        name: "std.concurrent.atomic",
        signature: "fn std.concurrent.atomic(initial: Int) -> AtomicInt",
        doc: "Create an atomic integer cell.",
    },
    FunctionDoc {
        name: "std.concurrent.mutex",
        signature: "fn std.concurrent.mutex<T>(value: T) -> Mutex<T>",
        doc: "Create a mutex-guarded value.",
    },
    FunctionDoc {
        name: "std.concurrent.parallelMap",
        signature: "fn std.concurrent.parallelMap<T, U>(items: List<T>, work: fn(T) -> U) -> List<U>",
        doc: "Apply a function to every item and return the results in order.",
    },
    FunctionDoc {
        name: "std.net.isSupported",
        signature: "fn std.net.isSupported() -> Bool",
        doc: "True when this target provides TCP and UDP sockets.",
    },
    FunctionDoc {
        name: "std.db.inMemory",
        signature: "fn std.db.inMemory() -> Database",
        doc: "Open an in-memory JSON document database.",
    },
    FunctionDoc {
        name: "std.media.newImageFilled",
        signature: "fn std.media.newImageFilled(width: Int, height: Int, r: Int, g: Int, b: Int, a: Int) -> Result<Image, MediaError>",
        doc: "Create an RGBA image filled with one colour.",
    },
    FunctionDoc {
        name: "std.media.encodeWav",
        signature: "fn std.media.encodeWav(samples: List<Number>, sampleRate: Int) -> Result<List<Int>, MediaError>",
        doc: "Encode mono 16-bit PCM samples as WAV bytes.",
    },
    FunctionDoc {
        name: "std.gui.label",
        signature: "fn std.gui.label(text: Text) -> Json",
        doc: "Create a GUI label widget description.",
    },
    FunctionDoc {
        name: "std.gui.layout",
        signature: "fn std.gui.layout(tree: Json, width: Int, height: Int) -> Result<Json, MediaError>",
        doc: "Compute layout boxes for a headless widget tree.",
    },
    FunctionDoc {
        name: "std.gui.renderSvg",
        signature: "fn std.gui.renderSvg(tree: Json, theme: Text = \"light\") -> Text",
        doc: "Render a laid-out widget tree as SVG.",
    },
    FunctionDoc {
        name: "std.reflect.typeName",
        signature: "fn std.reflect.typeName(value: Any) -> Text",
        doc: "Return the runtime type name of a value.",
    },
    FunctionDoc {
        name: "std.reflect.fields",
        signature: "fn std.reflect.fields(value: Any) -> List<Text>",
        doc: "Return the sorted field names of a record or class value.",
    },
    FunctionDoc {
        name: "std.debug.dump",
        signature: "fn std.debug.dump(value: Any) -> Text",
        doc: "Format a readable debug representation.",
    },
    FunctionDoc {
        name: "std.bench.measure",
        signature: "fn std.bench.measure<T>(iterations: Int, body: fn() -> T) -> Int",
        doc: "Run `body` `iterations` times and return elapsed nanoseconds.",
    },
    FunctionDoc {
        name: "std.io.bufferedReader",
        signature: "fn std.io.bufferedReader(file: File) -> BufferedReader",
        doc: "Add buffered line and chunk reads to an open file.",
    },
    FunctionDoc {
        name: "std.io.memoryWriter",
        signature: "fn std.io.memoryWriter() -> BufferedWriter",
        doc: "Create an in-memory byte and text writer.",
    },
    FunctionDoc {
        name: "std.fs.createTempDir",
        signature: "fn std.fs.createTempDir(prefix: Text = \"morrow-\") -> Result<Text, IOError>",
        doc: "Create a uniquely named temporary directory and return its path.",
    },
    FunctionDoc {
        name: "std.time.dateTimeFromParts",
        signature: "fn std.time.dateTimeFromParts(year: Int, month: Int, day: Int, hour: Int, minute: Int, second: Int) -> Result<DateTime, ParseError>",
        doc: "Build a UTC date-time from calendar fields.",
    },
    FunctionDoc {
        name: "std.sys.spawn",
        signature: "fn std.sys.spawn(program: Text, args: List<Text>) -> Child",
        doc: "Start a child process with piped standard streams.",
    },
];

const TEXT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of Unicode characters.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the text has no characters.",
    },
    MethodDoc {
        name: "trim",
        signature: "fn trim() -> Text",
        doc: "Remove leading and trailing whitespace.",
    },
    MethodDoc {
        name: "toLower",
        signature: "fn toLower() -> Text",
        doc: "Copy with lower-case letters.",
    },
    MethodDoc {
        name: "toUpper",
        signature: "fn toUpper() -> Text",
        doc: "Copy with upper-case letters.",
    },
    MethodDoc {
        name: "split",
        signature: "fn split(separator: Text) -> Text[]",
        doc: "Split on a separator.",
    },
    MethodDoc {
        name: "splitWhitespace",
        signature: "fn splitWhitespace() -> Text[]",
        doc: "Split on runs of whitespace and drop empty parts.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(needle: Text) -> Bool",
        doc: "True when the text contains `needle`.",
    },
    MethodDoc {
        name: "startsWith",
        signature: "fn startsWith(prefix: Text) -> Bool",
        doc: "True when the text starts with `prefix`.",
    },
    MethodDoc {
        name: "endsWith",
        signature: "fn endsWith(suffix: Text) -> Bool",
        doc: "True when the text ends with `suffix`.",
    },
    MethodDoc {
        name: "replace",
        signature: "fn replace(from: Text, to: Text) -> Text",
        doc: "Replace every match of `from` with `to`.",
    },
    MethodDoc {
        name: "chars",
        signature: "fn chars() -> Char[]",
        doc: "The characters as a list.",
    },
    MethodDoc {
        name: "parseInt",
        signature: "fn parseInt() -> Result<Int, ParseError>",
        doc: "Parse the trimmed text as an integer.",
    },
    MethodDoc {
        name: "lines",
        signature: "fn lines() -> Text[]",
        doc: "Split the text into lines on `\\n` or `\\r\\n`.",
    },
    MethodDoc {
        name: "bytes",
        signature: "fn bytes() -> Int[]",
        doc: "The UTF-8 bytes as integers from 0 to 255.",
    },
    MethodDoc {
        name: "charAt",
        signature: "fn charAt(index: Int) -> Char?",
        doc: "Character at a Unicode character index, or `.None` when out of bounds.",
    },
    MethodDoc {
        name: "codePointAt",
        signature: "fn codePointAt(index: Int) -> Int?",
        doc: "Unicode code point at a character index, or `.None` when out of bounds.",
    },
    MethodDoc {
        name: "slice",
        signature: "fn slice(start: Int, end: Int) -> Text?",
        doc: "Substring from character index `start` up to `end`, or `.None` when the range is invalid. The end index is exclusive.",
    },
    MethodDoc {
        name: "indexOf",
        signature: "fn indexOf(needle: Text) -> Int?",
        doc: "Character index of the first match of `needle`, or `.None` when missing.",
    },
    MethodDoc {
        name: "lastIndexOf",
        signature: "fn lastIndexOf(needle: Text) -> Int?",
        doc: "Character index of the last match of `needle`, or `.None` when missing.",
    },
];

const LIST_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the list has no elements.",
    },
    MethodDoc {
        name: "get",
        signature: "fn get(index: Int) -> T?",
        doc: "Element at `index`, or `.None` when out of bounds.",
    },
    MethodDoc {
        name: "first",
        signature: "fn first() -> T?",
        doc: "First element, or `.None` when the list is empty.",
    },
    MethodDoc {
        name: "last",
        signature: "fn last() -> T?",
        doc: "Last element, or `.None` when the list is empty.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
    },
    MethodDoc {
        name: "indexOf",
        signature: "fn indexOf(value: T) -> Int?",
        doc: "Index of the first element equal to `value`, or `.None` when missing.",
    },
    MethodDoc {
        name: "lastIndexOf",
        signature: "fn lastIndexOf(value: T) -> Int?",
        doc: "Index of the last element equal to `value`, or `.None` when missing.",
    },
    MethodDoc {
        name: "push",
        signature: "fn push(value: T)",
        doc: "Add one element to the end.",
    },
    MethodDoc {
        name: "add",
        signature: "fn add(value: T)",
        doc: "Alias of `push`; add one element to the end.",
    },
    MethodDoc {
        name: "pop",
        signature: "fn pop() -> T?",
        doc: "Remove and return the last element, or `.None` when empty.",
    },
    MethodDoc {
        name: "insert",
        signature: "fn insert(index: Int, value: T)",
        doc: "Insert `value` at `index` (0 through the length). Panics when `index` is negative or greater than the length.",
    },
    MethodDoc {
        name: "removeAt",
        signature: "fn removeAt(index: Int) -> T?",
        doc: "Remove and return the element at `index`, or `.None` when out of bounds.",
    },
    MethodDoc {
        name: "remove",
        signature: "fn remove(value: T) -> Bool",
        doc: "Remove the first element equal to `value`. Returns true when an element was removed.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all elements.",
    },
    MethodDoc {
        name: "retain",
        signature: "fn retain(predicate: fn(T) -> Bool)",
        doc: "Keep only the elements whose predicate returns true.",
    },
    MethodDoc {
        name: "reversed",
        signature: "fn reversed() -> List<T>",
        doc: "Return a new list with the elements in reverse order. The original list is unchanged.",
    },
    MethodDoc {
        name: "reverse",
        signature: "fn reverse()",
        doc: "Reverse the elements in place.",
    },
    MethodDoc {
        name: "join",
        signature: "fn join(separator: Text) -> Text",
        doc: "Join the displayed elements with `separator`.",
    },
    MethodDoc {
        name: "sort",
        signature: "fn sort()",
        doc: "Sort in place.",
    },
    MethodDoc {
        name: "sortBy",
        signature: "fn sortBy(key: fn(T) -> K)",
        doc: "Sort in place by a key function.",
    },
    MethodDoc {
        name: "sorted",
        signature: "fn sorted() -> List<T>",
        doc: "Return a sorted copy.",
    },
    MethodDoc {
        name: "sortedBy",
        signature: "fn sortedBy(key: fn(T) -> K) -> List<T>",
        doc: "Return a copy sorted by a key function.",
    },
    MethodDoc {
        name: "map",
        signature: "fn map(f: fn(T) -> U) -> List<U>",
        doc: "Transform every element eagerly.",
    },
    MethodDoc {
        name: "filter",
        signature: "fn filter(f: fn(T) -> Bool) -> List<T>",
        doc: "Keep the elements whose predicate is true.",
    },
    MethodDoc {
        name: "any",
        signature: "fn any(predicate: fn(T) -> Bool) -> Bool",
        doc: "True when any element makes `predicate` true. Stops at the first true result; false for an empty list.",
    },
    MethodDoc {
        name: "all",
        signature: "fn all(predicate: fn(T) -> Bool) -> Bool",
        doc: "True when every element makes `predicate` true. Stops at the first false result; true for an empty list.",
    },
    MethodDoc {
        name: "find",
        signature: "fn find(predicate: fn(T) -> Bool) -> T?",
        doc: "First element whose predicate is true, or `.None` when missing. Stops after the first match.",
    },
    MethodDoc {
        name: "findIndex",
        signature: "fn findIndex(predicate: fn(T) -> Bool) -> Int?",
        doc: "Index of the first element whose predicate is true, or `.None` when missing.",
    },
    MethodDoc {
        name: "count",
        signature: "fn count(predicate: fn(T) -> Bool) -> Int",
        doc: "Number of elements whose predicate is true.",
    },
    MethodDoc {
        name: "forEach",
        signature: "fn forEach(action: fn(T) -> Unit)",
        doc: "Call `action` on every element in order, eagerly.",
    },
    MethodDoc {
        name: "fold",
        signature: "fn fold<U>(initial: U, combine: fn(U, T) -> U) -> U",
        doc: "Left fold: combine the accumulator with each element from left to right. Returns `initial` for an empty list.",
    },
    MethodDoc {
        name: "reduce",
        signature: "fn reduce(combine: fn(T, T) -> T) -> T?",
        doc: "Combine the elements from left to right with no initial value. Returns `.None` for an empty list and does not call `combine` for one element.",
    },
    MethodDoc {
        name: "flatMap",
        signature: "fn flatMap(f: fn(T) -> List<U>) -> List<U>",
        doc: "Apply `f` to every element and join the returned lists in order.",
    },
    MethodDoc {
        name: "chunked",
        signature: "fn chunked(size: Int) -> List<List<T>>",
        doc: "Split into consecutive lists of `size` elements; the last chunk may be shorter. Panics when `size` is not positive.",
    },
    MethodDoc {
        name: "take",
        signature: "fn take(count: Int) -> List<T>",
        doc: "Return a new list with the first `count` elements. A negative count panics.",
    },
    MethodDoc {
        name: "drop",
        signature: "fn drop(count: Int) -> List<T>",
        doc: "Return a new list without the first `count` elements. A negative count panics.",
    },
    MethodDoc {
        name: "toSet",
        signature: "fn toSet() -> Set<T>",
        doc: "Convert to a set, keeping first-seen order and dropping duplicates.",
    },
    MethodDoc {
        name: "toQueue",
        signature: "fn toQueue() -> Queue<T>",
        doc: "Convert to a queue with the same order, front first.",
    },
    MethodDoc {
        name: "toStack",
        signature: "fn toStack() -> Stack<T>",
        doc: "Convert to a stack with the same bottom-to-top order; the last list element is on top.",
    },
    MethodDoc {
        name: "toDeque",
        signature: "fn toDeque() -> Deque<T>",
        doc: "Convert to a deque with the same front-to-back order.",
    },
];

const MAP_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of entries.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the map has no entries.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all entries.",
    },
    MethodDoc {
        name: "insert",
        signature: "fn insert(key: K, value: V)",
        doc: "Add or replace one entry.",
    },
    MethodDoc {
        name: "get",
        signature: "fn get(key: K) -> V?",
        doc: "Value for `key`, or `.None`.",
    },
    MethodDoc {
        name: "containsKey",
        signature: "fn containsKey(key: K) -> Bool",
        doc: "True when the key is present.",
    },
    MethodDoc {
        name: "remove",
        signature: "fn remove(key: K) -> V?",
        doc: "Remove a key and return its value.",
    },
    MethodDoc {
        name: "containsValue",
        signature: "fn containsValue(value: V) -> Bool",
        doc: "True when an entry has an equal value.",
    },
    MethodDoc {
        name: "keys",
        signature: "fn keys() -> List<K>",
        doc: "All keys in insertion order.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> List<V>",
        doc: "All values in insertion order.",
    },
    MethodDoc {
        name: "entries",
        signature: "fn entries() -> List<(K, V)>",
        doc: "Key and value pairs.",
    },
    MethodDoc {
        name: "sorted",
        signature: "fn sorted() -> Map<K, V>",
        doc: "Return a copy sorted by key.",
    },
    MethodDoc {
        name: "getOrElse",
        signature: "fn getOrElse(key: K, fallback: V) -> V",
        doc: "Value for `key`, or `fallback` when the key is missing.",
    },
    MethodDoc {
        name: "merge",
        signature: "fn merge(other: Map<K, V>) -> Map<K, V>",
        doc:
            "Return a new map with this map's entries updated by `other`; values from `other` win.",
    },
    MethodDoc {
        name: "mapValues",
        signature: "fn mapValues(f: fn(V) -> U) -> Map<K, U>",
        doc: "Transform every value, keeping keys and insertion order.",
    },
];

const SET_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the set has no elements.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
    },
    MethodDoc {
        name: "insert",
        signature: "fn insert(value: T) -> Bool",
        doc: "Add `value` when no equal element is present. Returns true when the set changed.",
    },
    MethodDoc {
        name: "remove",
        signature: "fn remove(value: T) -> Bool",
        doc: "Remove the element equal to `value`. Returns true when an element was removed.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all elements.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> List<T>",
        doc: "All elements in insertion order.",
    },
    MethodDoc {
        name: "sorted",
        signature: "fn sorted() -> List<T>",
        doc: "Return a sorted list of the elements. Needs ordered elements.",
    },
    MethodDoc {
        name: "union",
        signature: "fn union(other: Set<T>) -> Set<T>",
        doc: "Return a new set with elements from this set and `other`.",
    },
    MethodDoc {
        name: "intersection",
        signature: "fn intersection(other: Set<T>) -> Set<T>",
        doc: "Return a new set with elements present in both sets.",
    },
    MethodDoc {
        name: "difference",
        signature: "fn difference(other: Set<T>) -> Set<T>",
        doc: "Return a new set with elements in this set that are not in `other`.",
    },
    MethodDoc {
        name: "symmetricDifference",
        signature: "fn symmetricDifference(other: Set<T>) -> Set<T>",
        doc: "Return a new set with elements in exactly one of the two sets.",
    },
    MethodDoc {
        name: "isSubsetOf",
        signature: "fn isSubsetOf(other: Set<T>) -> Bool",
        doc: "True when every element of this set is in `other`.",
    },
    MethodDoc {
        name: "isSupersetOf",
        signature: "fn isSupersetOf(other: Set<T>) -> Bool",
        doc: "True when every element of `other` is in this set.",
    },
];

const QUEUE_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the queue has no elements.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all elements.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> List<T>",
        doc: "Elements from front to back as a list.",
    },
    MethodDoc {
        name: "enqueue",
        signature: "fn enqueue(value: T)",
        doc: "Add `value` to the back.",
    },
    MethodDoc {
        name: "dequeue",
        signature: "fn dequeue() -> T?",
        doc: "Remove and return the front element, or `.None` when empty.",
    },
    MethodDoc {
        name: "front",
        signature: "fn front() -> T?",
        doc: "Front element without removing it, or `.None` when empty.",
    },
    MethodDoc {
        name: "back",
        signature: "fn back() -> T?",
        doc: "Back element without removing it, or `.None` when empty.",
    },
];

const STACK_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the stack has no elements.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all elements.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> List<T>",
        doc: "Elements from bottom to top as a list; the last element is on top.",
    },
    MethodDoc {
        name: "push",
        signature: "fn push(value: T)",
        doc: "Add `value` to the top.",
    },
    MethodDoc {
        name: "pop",
        signature: "fn pop() -> T?",
        doc: "Remove and return the top element, or `.None` when empty.",
    },
    MethodDoc {
        name: "peek",
        signature: "fn peek() -> T?",
        doc: "Top element without removing it, or `.None` when empty.",
    },
];

const DEQUE_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the deque has no elements.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all elements.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> List<T>",
        doc: "Elements from front to back as a list.",
    },
    MethodDoc {
        name: "pushFront",
        signature: "fn pushFront(value: T)",
        doc: "Add `value` to the front.",
    },
    MethodDoc {
        name: "pushBack",
        signature: "fn pushBack(value: T)",
        doc: "Add `value` to the back.",
    },
    MethodDoc {
        name: "popFront",
        signature: "fn popFront() -> T?",
        doc: "Remove and return the front element, or `.None` when empty.",
    },
    MethodDoc {
        name: "popBack",
        signature: "fn popBack() -> T?",
        doc: "Remove and return the back element, or `.None` when empty.",
    },
    MethodDoc {
        name: "front",
        signature: "fn front() -> T?",
        doc: "Front element without removing it, or `.None` when empty.",
    },
    MethodDoc {
        name: "back",
        signature: "fn back() -> T?",
        doc: "Back element without removing it, or `.None` when empty.",
    },
];

const TEXT_BUILDER_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "append",
        signature: "fn append(text: Text)",
        doc: "Append `text` to the buffer.",
    },
    MethodDoc {
        name: "appendChar",
        signature: "fn appendChar(ch: Char)",
        doc: "Append one character to the buffer.",
    },
    MethodDoc {
        name: "appendLine",
        signature: "fn appendLine(text: Text)",
        doc: "Append `text` and a newline character.",
    },
    MethodDoc {
        name: "clear",
        signature: "fn clear()",
        doc: "Remove all text from the buffer.",
    },
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of Unicode characters in the buffer.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the buffer has no text.",
    },
    MethodDoc {
        name: "build",
        signature: "fn build() -> Text",
        doc:
            "Return the buffered text as an immutable `Text` value. The buffer keeps its contents.",
    },
];

const OPTION_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "isSome",
        signature: "fn isSome() -> Bool",
        doc: "True for `.Some`.",
    },
    MethodDoc {
        name: "isNone",
        signature: "fn isNone() -> Bool",
        doc: "True for `.None`.",
    },
    MethodDoc {
        name: "unwrapOr",
        signature: "fn unwrapOr(fallback: T) -> T",
        doc: "The value, or `fallback` when absent.",
    },
    MethodDoc {
        name: "orElse",
        signature: "fn orElse(other: Option<T>) -> Option<T>",
        doc: "This option when it is `.Some`, otherwise `other`.",
    },
    MethodDoc {
        name: "unwrapOrElse",
        signature: "fn unwrapOrElse(fallback: fn() -> T) -> T",
        doc: "The value, or the result of calling `fallback` when absent. `fallback` is not called for `.Some`.",
    },
    MethodDoc {
        name: "unwrap",
        signature: "fn unwrap() -> T",
        doc: "The value. Panics on `.None`.",
    },
    MethodDoc {
        name: "map",
        signature: "fn map<U>(transform: fn(T) -> U) -> Option<U>",
        doc: "Apply `transform` to the value inside `.Some`; `.None` stays `.None`.",
    },
    MethodDoc {
        name: "filter",
        signature: "fn filter(predicate: fn(T) -> Bool) -> Option<T>",
        doc: "Keep `.Some` when `predicate` returns true; otherwise return `.None`.",
    },
    MethodDoc {
        name: "andThen",
        signature: "fn andThen<U>(transform: fn(T) -> Option<U>) -> Option<U>",
        doc: "Use `transform` on the value inside `.Some` and return its Option.",
    },
];

const RESULT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "isOk",
        signature: "fn isOk() -> Bool",
        doc: "True for `.Ok`.",
    },
    MethodDoc {
        name: "isErr",
        signature: "fn isErr() -> Bool",
        doc: "True for `.Err`.",
    },
    MethodDoc {
        name: "unwrapOr",
        signature: "fn unwrapOr(fallback: T) -> T",
        doc: "The success value, or `fallback`.",
    },
    MethodDoc {
        name: "ok",
        signature: "fn ok() -> Option<T>",
        doc: "`.Some(value)` for `.Ok`, or `.None` for `.Err`.",
    },
    MethodDoc {
        name: "err",
        signature: "fn err() -> Option<E>",
        doc: "`.Some(error)` for `.Err`, or `.None` for `.Ok`.",
    },
    MethodDoc {
        name: "unwrapOrElse",
        signature: "fn unwrapOrElse(fallback: fn(E) -> T) -> T",
        doc: "The success value, or the result of calling `fallback` with the error for `.Err`.",
    },
    MethodDoc {
        name: "mapErr",
        signature: "fn mapErr<F>(transform: fn(E) -> F) -> Result<T, F>",
        doc: "Apply `transform` to the error inside `.Err`; `.Ok` is unchanged.",
    },
    MethodDoc {
        name: "map",
        signature: "fn map<U>(transform: fn(T) -> U) -> Result<U, E>",
        doc: "Apply `transform` to the value inside `.Ok`; `.Err` is unchanged.",
    },
    MethodDoc {
        name: "andThen",
        signature: "fn andThen<U>(transform: fn(T) -> Result<U, E>) -> Result<U, E>",
        doc:
            "Use `transform` on the value inside `.Ok` and return its Result; `.Err` is unchanged.",
    },
];

const RANGE_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "start",
        signature: "fn start() -> Int",
        doc: "The inclusive start of the range.",
    },
    MethodDoc {
        name: "end",
        signature: "fn end() -> Int",
        doc: "The end bound of the range.",
    },
    MethodDoc {
        name: "isInclusive",
        signature: "fn isInclusive() -> Bool",
        doc: "True for `a..=b`; false for `a..b`.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: Int) -> Bool",
        doc: "True when `value` is an element of the range.",
    },
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of elements in the range; zero for an empty range.",
    },
];

const JSON_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "asText",
        signature: "fn asText() -> Text?",
        doc: "This value as text.",
    },
    MethodDoc {
        name: "asInt",
        signature: "fn asInt() -> Int?",
        doc: "This value as an integer.",
    },
    MethodDoc {
        name: "asFloat",
        signature: "fn asFloat() -> Float?",
        doc: "This value as a float.",
    },
    MethodDoc {
        name: "asBool",
        signature: "fn asBool() -> Bool?",
        doc: "This value as a Boolean.",
    },
    MethodDoc {
        name: "asArray",
        signature: "fn asArray() -> Json[]?",
        doc: "This value as a list of JSON values.",
    },
    MethodDoc {
        name: "asList",
        signature: "fn asList() -> Json[]?",
        doc: "Alias of `asArray`.",
    },
    MethodDoc {
        name: "asObject",
        signature: "fn asObject() -> Map<Text, Json>?",
        doc: "This value as an object.",
    },
    MethodDoc {
        name: "has",
        signature: "fn has(key: Text) -> Bool",
        doc: "True when the object has `key`.",
    },
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Length of an array, object or text.",
    },
    MethodDoc {
        name: "text",
        signature: "fn text(key: Text) -> Text?",
        doc: "Text field `key`.",
    },
    MethodDoc {
        name: "int",
        signature: "fn int(key: Text) -> Int?",
        doc: "Integer field `key`.",
    },
    MethodDoc {
        name: "float",
        signature: "fn float(key: Text) -> Float?",
        doc: "Float field `key`.",
    },
    MethodDoc {
        name: "bool",
        signature: "fn bool(key: Text) -> Bool?",
        doc: "Boolean field `key`.",
    },
    MethodDoc {
        name: "array",
        signature: "fn array(key: Text) -> Json[]?",
        doc: "Array field `key`.",
    },
    MethodDoc {
        name: "object",
        signature: "fn object(key: Text) -> Map<Text, Json>?",
        doc: "Object field `key`.",
    },
    MethodDoc {
        name: "at",
        signature: "fn at(pointer: Text) -> Json?",
        doc: "Value at a JSON pointer.",
    },
    MethodDoc {
        name: "require",
        signature: "fn require(pointer: Text) -> Result<Json, JsonError>",
        doc: "Value at a JSON pointer, or an error.",
    },
];

const FS_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "readText",
        signature: "fn readText(path: Text) -> Result<Text, IoError>",
        doc: "Read a UTF-8 file.",
    },
    MethodDoc {
        name: "writeText",
        signature: "fn writeText(path: Text, text: Text) -> Result<Unit, IoError>",
        doc: "Write a UTF-8 file.",
    },
    MethodDoc {
        name: "exists",
        signature: "fn exists(path: Text) -> Bool",
        doc: "True when the path exists.",
    },
];

const ASSETS_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "exists",
        signature: "fn exists(name: Text) -> Bool",
        doc: "True when the asset is embedded.",
    },
    MethodDoc {
        name: "readText",
        signature: "fn readText(name: Text) -> Result<Text, IoError>",
        doc: "Read an embedded asset as UTF-8 text.",
    },
    MethodDoc {
        name: "entries",
        signature: "fn entries() -> Text[]",
        doc: "Names of all embedded assets.",
    },
];

const ARGS_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "len",
        signature: "fn len() -> Int",
        doc: "Number of program arguments.",
    },
    MethodDoc {
        name: "get",
        signature: "fn get(index: Int) -> Text?",
        doc: "Argument at `index`, or `.None`.",
    },
];

const CLOCK_METHODS: &[MethodDoc] = &[MethodDoc {
    name: "nowMillis",
    signature: "fn nowMillis() -> Int",
    doc: "Milliseconds since the Unix epoch.",
}];

const STDIN_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "readLine",
        signature: "fn readLine() -> Text?",
        doc: "Read one line and strip its line ending; `.None` at end of input.",
    },
    MethodDoc {
        name: "readAll",
        signature: "fn readAll() -> Text",
        doc: "Read all remaining text from standard input.",
    },
    MethodDoc {
        name: "readText",
        signature: "fn readText() -> Result<Text, IOError>",
        doc: "Read all remaining text from standard input, or return an `IOError`.",
    },
];

const STDOUT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "write",
        signature: "fn write<T: Display>(value: T) -> Unit",
        doc: "Write `value` to this stream without a newline.",
    },
    MethodDoc {
        name: "writeLine",
        signature: "fn writeLine<T: Display>(value: T) -> Unit",
        doc: "Write `value` and a newline to this stream.",
    },
    MethodDoc {
        name: "flush",
        signature: "fn flush() -> Unit",
        doc: "Flush buffered output.",
    },
];

const TEXT_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "byteLen",
        signature: "fn byteLen() -> Int",
        doc: "Number of UTF-8 bytes (not Unicode characters).",
    },
    MethodDoc {
        name: "trimStart",
        signature: "fn trimStart() -> Text",
        doc: "Remove leading whitespace.",
    },
    MethodDoc {
        name: "trimEnd",
        signature: "fn trimEnd() -> Text",
        doc: "Remove trailing whitespace.",
    },
    MethodDoc {
        name: "reverse",
        signature: "fn reverse() -> Text",
        doc: "Reverse the characters (Unicode-safe).",
    },
    MethodDoc {
        name: "repeat",
        signature: "fn repeat(count: Int) -> Text",
        doc: "Repeat the text `count` times.",
    },
    MethodDoc {
        name: "padStart",
        signature: "fn padStart(width: Int, fill: Text) -> Text",
        doc: "Pad on the left to a character width using repeating `fill`.",
    },
    MethodDoc {
        name: "padEnd",
        signature: "fn padEnd(width: Int, fill: Text) -> Text",
        doc: "Pad on the right to a character width using repeating `fill`.",
    },
    MethodDoc {
        name: "capitalize",
        signature: "fn capitalize() -> Text",
        doc: "Uppercase the first character and keep the rest.",
    },
    MethodDoc {
        name: "replaceFirst",
        signature: "fn replaceFirst(from: Text, to: Text) -> Text",
        doc: "Replace only the first match.",
    },
    MethodDoc {
        name: "stripPrefix",
        signature: "fn stripPrefix(prefix: Text) -> Text?",
        doc: "Remove a leading prefix, or `.None` when absent.",
    },
    MethodDoc {
        name: "stripSuffix",
        signature: "fn stripSuffix(suffix: Text) -> Text?",
        doc: "Remove a trailing suffix, or `.None` when absent.",
    },
    MethodDoc {
        name: "count",
        signature: "fn count(needle: Text) -> Int",
        doc: "Number of non-overlapping occurrences.",
    },
    MethodDoc {
        name: "words",
        signature: "fn words() -> Text[]",
        doc: "Split on whitespace and drop empty parts.",
    },
    MethodDoc {
        name: "isBlank",
        signature: "fn isBlank() -> Bool",
        doc: "True when empty or only whitespace.",
    },
    MethodDoc {
        name: "parseFloat",
        signature: "fn parseFloat() -> Result<Float, ParseError>",
        doc: "Parse trimmed text as a float.",
    },
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<Char>",
        doc: "Lazy iterator over the characters.",
    },
];

const INT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "toText",
        signature: "fn toText() -> Text",
        doc: "Decimal text.",
    },
    MethodDoc {
        name: "toFloat",
        signature: "fn toFloat() -> Float",
        doc: "Convert to a float.",
    },
    MethodDoc {
        name: "abs",
        signature: "fn abs() -> Int",
        doc: "Absolute value; panics on overflow.",
    },
    MethodDoc {
        name: "sign",
        signature: "fn sign() -> Int",
        doc: "-1, 0 or 1.",
    },
    MethodDoc {
        name: "isEven",
        signature: "fn isEven() -> Bool",
        doc: "True when divisible by 2.",
    },
    MethodDoc {
        name: "isOdd",
        signature: "fn isOdd() -> Bool",
        doc: "True when not divisible by 2.",
    },
    MethodDoc {
        name: "pow",
        signature: "fn pow(exponent: Int) -> Int",
        doc: "Integer power with overflow check.",
    },
    MethodDoc {
        name: "clamp",
        signature: "fn clamp(min: Int, max: Int) -> Int",
        doc: "Limit the value to `[min, max]`.",
    },
    MethodDoc {
        name: "min",
        signature: "fn min(other: Int) -> Int",
        doc: "Smaller of two values.",
    },
    MethodDoc {
        name: "max",
        signature: "fn max(other: Int) -> Int",
        doc: "Larger of two values.",
    },
];

const FLOAT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "toText",
        signature: "fn toText() -> Text",
        doc: "Display text.",
    },
    MethodDoc {
        name: "toInt",
        signature: "fn toInt() -> Int?",
        doc: "Truncate toward zero; `.None` when out of range or not finite.",
    },
    MethodDoc {
        name: "roundToInt",
        signature: "fn roundToInt() -> Int?",
        doc: "Round to nearest; `.None` when out of range or not finite.",
    },
    MethodDoc {
        name: "isFinite",
        signature: "fn isFinite() -> Bool",
        doc: "True when neither infinite nor NaN.",
    },
    MethodDoc {
        name: "min",
        signature: "fn min(other: Float) -> Float",
        doc: "Smaller of two values.",
    },
    MethodDoc {
        name: "max",
        signature: "fn max(other: Float) -> Float",
        doc: "Larger of two values.",
    },
    MethodDoc {
        name: "clamp",
        signature: "fn clamp(min: Float, max: Float) -> Float",
        doc: "Limit the value to `[min, max]`.",
    },
];

const BOOL_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "toText",
        signature: "fn toText() -> Text",
        doc: "`true` or `false`.",
    },
    MethodDoc {
        name: "toInt",
        signature: "fn toInt() -> Int",
        doc: "1 for true, 0 for false.",
    },
];

const CHAR_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "isDigit",
        signature: "fn isDigit() -> Bool",
        doc: "ASCII digit test.",
    },
    MethodDoc {
        name: "isAlphabetic",
        signature: "fn isAlphabetic() -> Bool",
        doc: "Unicode alphabetic test.",
    },
    MethodDoc {
        name: "isAlphanumeric",
        signature: "fn isAlphanumeric() -> Bool",
        doc: "Unicode alphabetic or numeric test.",
    },
    MethodDoc {
        name: "isWhitespace",
        signature: "fn isWhitespace() -> Bool",
        doc: "Unicode whitespace test.",
    },
    MethodDoc {
        name: "isUpper",
        signature: "fn isUpper() -> Bool",
        doc: "Uppercase character test.",
    },
    MethodDoc {
        name: "isLower",
        signature: "fn isLower() -> Bool",
        doc: "Lowercase character test.",
    },
    MethodDoc {
        name: "isAscii",
        signature: "fn isAscii() -> Bool",
        doc: "True for U+0000 to U+007F.",
    },
    MethodDoc {
        name: "toUpper",
        signature: "fn toUpper() -> Text",
        doc: "Uppercase mapping as text.",
    },
    MethodDoc {
        name: "toLower",
        signature: "fn toLower() -> Text",
        doc: "Lowercase mapping as text.",
    },
    MethodDoc {
        name: "toText",
        signature: "fn toText() -> Text",
        doc: "One-character text.",
    },
    MethodDoc {
        name: "toInt",
        signature: "fn toInt() -> Int",
        doc: "Unicode scalar value.",
    },
];

const LIST_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<T>",
        doc: "Lazy iterator over a snapshot of the elements.",
    },
    MethodDoc {
        name: "sum",
        signature: "fn sum() -> Int",
        doc: "Sum of Int elements; panics on overflow.",
    },
    MethodDoc {
        name: "product",
        signature: "fn product() -> Int",
        doc: "Product of Int elements; panics on overflow.",
    },
    MethodDoc {
        name: "min",
        signature: "fn min() -> T?",
        doc: "Smallest element, or `.None` when empty.",
    },
    MethodDoc {
        name: "max",
        signature: "fn max() -> T?",
        doc: "Largest element, or `.None` when empty.",
    },
    MethodDoc {
        name: "minBy",
        signature: "fn minBy(key: fn(T) -> K) -> T?",
        doc: "Element with the smallest key.",
    },
    MethodDoc {
        name: "maxBy",
        signature: "fn maxBy(key: fn(T) -> K) -> T?",
        doc: "Element with the largest key.",
    },
    MethodDoc {
        name: "partition",
        signature: "fn partition(keep: fn(T) -> Bool) -> (List<T>, List<T>)",
        doc: "Split into matching and non-matching elements.",
    },
    MethodDoc {
        name: "groupBy",
        signature: "fn groupBy(key: fn(T) -> K) -> Map<K, List<T>>",
        doc: "Group elements by a key function.",
    },
    MethodDoc {
        name: "distinct",
        signature: "fn distinct() -> List<T>",
        doc: "Remove duplicates, keeping first-seen order.",
    },
    MethodDoc {
        name: "zip",
        signature: "fn zip(other: List<U>) -> List<(T, U)>",
        doc: "Pair items from two lists.",
    },
    MethodDoc {
        name: "enumerate",
        signature: "fn enumerate() -> List<(Int, T)>",
        doc: "Pair each item with its index.",
    },
    MethodDoc {
        name: "windowed",
        signature: "fn windowed(size: Int) -> List<List<T>>",
        doc: "Overlapping windows of `size` elements.",
    },
    MethodDoc {
        name: "sortedDescending",
        signature: "fn sortedDescending() -> List<T>",
        doc: "Sorted copy in descending order.",
    },
    MethodDoc {
        name: "sortDescending",
        signature: "fn sortDescending() -> Unit",
        doc: "Sort in place in descending order.",
    },
    MethodDoc {
        name: "binarySearch",
        signature: "fn binarySearch(value: T) -> Int?",
        doc: "Index in a sorted list, or `.None`.",
    },
    MethodDoc {
        name: "intersperse",
        signature: "fn intersperse(separator: T) -> List<T>",
        doc: "Insert a separator between adjacent items.",
    },
    MethodDoc {
        name: "flatten",
        signature: "fn flatten() -> List<U>",
        doc: "Concatenate a list of lists.",
    },
];

const MAP_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<(K, V)>",
        doc: "Lazy iterator over key/value pairs.",
    },
    MethodDoc {
        name: "filter",
        signature: "fn filter(keep: fn(V) -> Bool) -> Map<K, V>",
        doc: "Keep entries whose value matches.",
    },
    MethodDoc {
        name: "mapKeys",
        signature: "fn mapKeys(map: fn(K) -> K2) -> Map<K2, V>",
        doc: "Build a map with transformed keys.",
    },
    MethodDoc {
        name: "invert",
        signature: "fn invert() -> Map<V, K>",
        doc: "Swap keys and values; last duplicate wins.",
    },
    MethodDoc {
        name: "getOrInsert",
        signature: "fn getOrInsert(key: K, value: V) -> V",
        doc: "Return the existing value or insert and return `value`.",
    },
];

const SET_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<T>",
        doc: "Lazy iterator over the elements.",
    },
    MethodDoc {
        name: "toList",
        signature: "fn toList() -> List<T>",
        doc: "Elements as a list in insertion order.",
    },
    MethodDoc {
        name: "first",
        signature: "fn first() -> T?",
        doc: "First element, or `.None` when empty.",
    },
    MethodDoc {
        name: "map",
        signature: "fn map(transform: fn(T) -> U) -> Set<U>",
        doc: "Transform elements and keep unique results.",
    },
    MethodDoc {
        name: "filter",
        signature: "fn filter(keep: fn(T) -> Bool) -> Set<T>",
        doc: "Keep elements that match.",
    },
    MethodDoc {
        name: "fold",
        signature: "fn fold<U>(initial: U, combine: fn(U, T) -> U) -> U",
        doc: "Fold elements into an accumulator.",
    },
    MethodDoc {
        name: "any",
        signature: "fn any(test: fn(T) -> Bool) -> Bool",
        doc: "True when any element matches.",
    },
    MethodDoc {
        name: "all",
        signature: "fn all(test: fn(T) -> Bool) -> Bool",
        doc: "True when every element matches.",
    },
    MethodDoc {
        name: "count",
        signature: "fn count(test: fn(T) -> Bool) -> Int",
        doc: "Number of matching elements.",
    },
    MethodDoc {
        name: "isDisjointFrom",
        signature: "fn isDisjointFrom(other: Set<T>) -> Bool",
        doc: "True when the sets share no elements.",
    },
];

const COLLECTION_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<T>",
        doc: "Lazy iterator over the values.",
    },
    MethodDoc {
        name: "toList",
        signature: "fn toList() -> List<T>",
        doc: "Values as a list.",
    },
];

const TEXT_BUILDER_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "appendInt",
        signature: "fn appendInt(value: Int) -> Unit",
        doc: "Append an integer in decimal.",
    },
    MethodDoc {
        name: "appendFloat",
        signature: "fn appendFloat(value: Float) -> Unit",
        doc: "Append a float in display form.",
    },
    MethodDoc {
        name: "appendBool",
        signature: "fn appendBool(value: Bool) -> Unit",
        doc: "Append `true` or `false`.",
    },
];

const OPTION_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "okOr",
        signature: "fn okOr(error: E) -> Result<T, E>",
        doc: "Convert to a Result, using `error` for `.None`.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when `.Some` holds a value equal to `value`.",
    },
    MethodDoc {
        name: "mapOr",
        signature: "fn mapOr<U>(fallback: U, transform: fn(T) -> U) -> U",
        doc: "Map the value or return `fallback`.",
    },
    MethodDoc {
        name: "zip",
        signature: "fn zip<U>(other: Option<U>) -> Option<(T, U)>",
        doc: "Pair two present options; `.None` when either is absent.",
    },
    MethodDoc {
        name: "or",
        signature: "fn or(other: Option<T>) -> Option<T>",
        doc: "Return this option when present, otherwise `other`.",
    },
    MethodDoc {
        name: "expect",
        signature: "fn expect(message: Text) -> T",
        doc: "Return the value or panic with `message`.",
    },
    MethodDoc {
        name: "inspect",
        signature: "fn inspect(action: fn(T) -> Unit) -> Option<T>",
        doc: "Call `action` on a present value and return the option unchanged.",
    },
];

const RESULT_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "unwrap",
        signature: "fn unwrap() -> T",
        doc: "Return the success value or panic on `.Err`.",
    },
    MethodDoc {
        name: "expect",
        signature: "fn expect(message: Text) -> T",
        doc: "Return the success value or panic with `message`.",
    },
    MethodDoc {
        name: "mapOr",
        signature: "fn mapOr<U>(fallback: U, transform: fn(T) -> U) -> U",
        doc: "Map the success value or return `fallback`.",
    },
    MethodDoc {
        name: "or",
        signature: "fn or(other: Result<T, E>) -> Result<T, E>",
        doc: "Return this result when `.Ok`, otherwise `other`.",
    },
    MethodDoc {
        name: "inspect",
        signature: "fn inspect(action: fn(T) -> Unit) -> Result<T, E>",
        doc: "Call `action` on a success value and return the result unchanged.",
    },
];

const RANGE_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when the range contains no integers.",
    },
    MethodDoc {
        name: "values",
        signature: "fn values() -> Int[]",
        doc: "All integers in the range as a list.",
    },
    MethodDoc {
        name: "iter",
        signature: "fn iter() -> Iterator<Int>",
        doc: "Lazy iterator over the range.",
    },
    MethodDoc {
        name: "first",
        signature: "fn first() -> Int?",
        doc: "First integer, or `.None` when empty.",
    },
    MethodDoc {
        name: "last",
        signature: "fn last() -> Int?",
        doc: "Last integer, or `.None` when empty.",
    },
];

const ITERATOR_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "next",
        signature: "fn next() -> T?",
        doc: "Advance and return the next value, or `.None` at the end.",
    },
    MethodDoc {
        name: "peek",
        signature: "fn peek() -> T?",
        doc: "Return the next value without consuming it.",
    },
    MethodDoc {
        name: "map",
        signature: "fn map<U>(transform: fn(T) -> U) -> Iterator<U>",
        doc: "Lazily transform each value.",
    },
    MethodDoc {
        name: "filter",
        signature: "fn filter(keep: fn(T) -> Bool) -> Iterator<T>",
        doc: "Lazily keep matching values.",
    },
    MethodDoc {
        name: "take",
        signature: "fn take(count: Int) -> Iterator<T>",
        doc: "Limit to the first `count` values.",
    },
    MethodDoc {
        name: "skip",
        signature: "fn skip(count: Int) -> Iterator<T>",
        doc: "Skip the first `count` values.",
    },
    MethodDoc {
        name: "takeWhile",
        signature: "fn takeWhile(test: fn(T) -> Bool) -> Iterator<T>",
        doc: "Take values while `test` holds.",
    },
    MethodDoc {
        name: "dropWhile",
        signature: "fn dropWhile(test: fn(T) -> Bool) -> Iterator<T>",
        doc: "Drop values while `test` holds.",
    },
    MethodDoc {
        name: "enumerate",
        signature: "fn enumerate() -> Iterator<(Int, T)>",
        doc: "Pair each value with its index.",
    },
    MethodDoc {
        name: "chain",
        signature: "fn chain(other: Iterator<T>) -> Iterator<T>",
        doc: "Yield this iterator then `other`.",
    },
    MethodDoc {
        name: "zip",
        signature: "fn zip<U>(other: Iterator<U>) -> Iterator<(T, U)>",
        doc: "Pair values from two iterators.",
    },
    MethodDoc {
        name: "flatMap",
        signature: "fn flatMap<U>(transform: fn(T) -> List<U>) -> Iterator<U>",
        doc: "Map each value to a list and yield all items.",
    },
    MethodDoc {
        name: "collect",
        signature: "fn collect() -> List<T>",
        doc: "Consume into a list.",
    },
    MethodDoc {
        name: "toList",
        signature: "fn toList() -> List<T>",
        doc: "Consume into a list.",
    },
    MethodDoc {
        name: "count",
        signature: "fn count() -> Int",
        doc: "Consume and count the values.",
    },
    MethodDoc {
        name: "forEach",
        signature: "fn forEach(action: fn(T) -> Unit) -> Unit",
        doc: "Call `action` for each value.",
    },
    MethodDoc {
        name: "fold",
        signature: "fn fold<U>(initial: U, combine: fn(U, T) -> U) -> U",
        doc: "Consume into an accumulator.",
    },
    MethodDoc {
        name: "reduce",
        signature: "fn reduce(combine: fn(T, T) -> T) -> T?",
        doc: "Combine values into one, or `.None` when empty.",
    },
    MethodDoc {
        name: "any",
        signature: "fn any(test: fn(T) -> Bool) -> Bool",
        doc: "True when any value matches (short-circuits).",
    },
    MethodDoc {
        name: "all",
        signature: "fn all(test: fn(T) -> Bool) -> Bool",
        doc: "True when every value matches (short-circuits).",
    },
    MethodDoc {
        name: "find",
        signature: "fn find(test: fn(T) -> Bool) -> T?",
        doc: "First matching value, or `.None`.",
    },
    MethodDoc {
        name: "first",
        signature: "fn first() -> T?",
        doc: "First value, or `.None` when empty.",
    },
    MethodDoc {
        name: "last",
        signature: "fn last() -> T?",
        doc: "Last value, or `.None` when empty.",
    },
    MethodDoc {
        name: "toSet",
        signature: "fn toSet() -> Set<T>",
        doc: "Consume into a set.",
    },
    MethodDoc {
        name: "toQueue",
        signature: "fn toQueue() -> Queue<T>",
        doc: "Consume into a queue.",
    },
    MethodDoc {
        name: "toStack",
        signature: "fn toStack() -> Stack<T>",
        doc: "Consume into a stack.",
    },
    MethodDoc {
        name: "toDeque",
        signature: "fn toDeque() -> Deque<T>",
        doc: "Consume into a deque.",
    },
    MethodDoc {
        name: "join",
        signature: "fn join(separator: Text) -> Text",
        doc: "Consume and join display text with `separator`.",
    },
    MethodDoc {
        name: "sum",
        signature: "fn sum() -> Int",
        doc: "Sum of Int values.",
    },
    MethodDoc {
        name: "product",
        signature: "fn product() -> Int",
        doc: "Product of Int values.",
    },
    MethodDoc {
        name: "min",
        signature: "fn min() -> T?",
        doc: "Smallest value, or `.None` when empty.",
    },
    MethodDoc {
        name: "max",
        signature: "fn max() -> T?",
        doc: "Largest value, or `.None` when empty.",
    },
];

const REGEX_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "pattern",
        signature: "fn pattern() -> Text",
        doc: "Original pattern text.",
    },
    MethodDoc {
        name: "groupCount",
        signature: "fn groupCount() -> Int",
        doc: "Number of capture groups.",
    },
    MethodDoc {
        name: "isMatch",
        signature: "fn isMatch(text: Text) -> Bool",
        doc: "True when the pattern matches anywhere in `text`.",
    },
    MethodDoc {
        name: "find",
        signature: "fn find(text: Text) -> Text?",
        doc: "First match as text, or `.None`.",
    },
    MethodDoc {
        name: "findIndex",
        signature: "fn findIndex(text: Text) -> Int?",
        doc: "Character index of the first match, or `.None`.",
    },
    MethodDoc {
        name: "findAll",
        signature: "fn findAll(text: Text) -> Text[]",
        doc: "All non-overlapping matches.",
    },
    MethodDoc {
        name: "replace",
        signature: "fn replace(text: Text, replacement: Text) -> Text",
        doc: "Replace every match; `$0` to `$9` insert groups.",
    },
    MethodDoc {
        name: "split",
        signature: "fn split(text: Text) -> Text[]",
        doc: "Split on matches.",
    },
];

const FILE_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "readLine",
        signature: "fn readLine() -> Result<Text?, IOError>",
        doc: "Read one line without its line ending, or `.None` at end of file.",
    },
    MethodDoc {
        name: "readAll",
        signature: "fn readAll() -> Result<Text, IOError>",
        doc: "Read all remaining text.",
    },
    MethodDoc {
        name: "readBytes",
        signature: "fn readBytes(max: Int) -> Result<Int[], IOError>",
        doc: "Read at most `max` bytes.",
    },
    MethodDoc {
        name: "write",
        signature: "fn write(text: Text) -> Result<Unit, IOError>",
        doc: "Write text to the buffered writer.",
    },
    MethodDoc {
        name: "writeLine",
        signature: "fn writeLine(text: Text) -> Result<Unit, IOError>",
        doc: "Write text followed by a newline.",
    },
    MethodDoc {
        name: "writeBytes",
        signature: "fn writeBytes(bytes: Int[]) -> Result<Unit, IOError>",
        doc: "Write byte values (0 to 255).",
    },
    MethodDoc {
        name: "flush",
        signature: "fn flush() -> Result<Unit, IOError>",
        doc: "Flush buffered data to disk.",
    },
    MethodDoc {
        name: "close",
        signature: "fn close() -> Result<Unit, IOError>",
        doc: "Flush and close the handle; later calls fail.",
    },
    MethodDoc {
        name: "isClosed",
        signature: "fn isClosed() -> Bool",
        doc: "True when the handle has been closed.",
    },
];

const ARG_PARSER_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "flag",
        signature: "fn flag(long: Text, short: Text, help: Text) -> Unit",
        doc: "Declare a Boolean flag. An empty short name means no short form.",
    },
    MethodDoc {
        name: "option",
        signature: "fn option(long: Text, short: Text, help: Text) -> Unit",
        doc: "Declare an option that takes a value.",
    },
    MethodDoc {
        name: "positional",
        signature: "fn positional(name: Text, help: Text, required: Bool) -> Unit",
        doc: "Declare a positional argument.",
    },
    MethodDoc {
        name: "command",
        signature: "fn command(name: Text, description: Text, parser: ArgParser) -> Unit",
        doc: "Register a subcommand parser.",
    },
    MethodDoc {
        name: "help",
        signature: "fn help() -> Text",
        doc: "Render generated help text.",
    },
    MethodDoc {
        name: "parse",
        signature: "fn parse(args: List<Text>) -> Result<ParsedArgs, ParseError>",
        doc: "Parse arguments; `-h`/`--help` yields a result with `help()` true.",
    },
];

const PARSED_ARGS_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "flag",
        signature: "fn flag(name: Text) -> Bool",
        doc: "True when the flag was given.",
    },
    MethodDoc {
        name: "option",
        signature: "fn option(name: Text) -> Text?",
        doc: "Option value, or `.None`.",
    },
    MethodDoc {
        name: "optionOr",
        signature: "fn optionOr(name: Text, fallback: Text) -> Text",
        doc: "Option value or `fallback`.",
    },
    MethodDoc {
        name: "optionAll",
        signature: "fn optionAll(name: Text) -> Text[]",
        doc: "Every value supplied for a repeatable option.",
    },
    MethodDoc {
        name: "positional",
        signature: "fn positional(index: Int) -> Text?",
        doc: "Positional argument by zero-based index.",
    },
    MethodDoc {
        name: "positionals",
        signature: "fn positionals() -> Text[]",
        doc: "All positional arguments in order.",
    },
    MethodDoc {
        name: "command",
        signature: "fn command() -> Text?",
        doc: "Selected subcommand name, or `.None`.",
    },
    MethodDoc {
        name: "commandArgs",
        signature: "fn commandArgs() -> ParsedArgs?",
        doc: "Parsed arguments of the selected subcommand.",
    },
    MethodDoc {
        name: "help",
        signature: "fn help() -> Bool",
        doc: "True when help was requested.",
    },
];

const PROCESS_OUTPUT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "exitCode",
        signature: "fn exitCode() -> Int",
        doc: "Child exit status.",
    },
    MethodDoc {
        name: "success",
        signature: "fn success() -> Bool",
        doc: "True when the exit code is zero.",
    },
    MethodDoc {
        name: "stdout",
        signature: "fn stdout() -> Text",
        doc: "Captured standard output.",
    },
    MethodDoc {
        name: "stderr",
        signature: "fn stderr() -> Text",
        doc: "Captured standard error.",
    },
];

const FS_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "readBytes",
        signature: "fn readBytes(path: Text) -> Result<Int[], IOError>",
        doc: "Read a whole file as byte values.",
    },
    MethodDoc {
        name: "writeBytes",
        signature: "fn writeBytes(path: Text, bytes: Int[]) -> Result<Unit, IOError>",
        doc: "Write byte values to a file.",
    },
    MethodDoc {
        name: "appendText",
        signature: "fn appendText(path: Text, text: Text) -> Result<Unit, IOError>",
        doc: "Append text to a file.",
    },
    MethodDoc {
        name: "copy",
        signature: "fn copy(from: Text, to: Text) -> Result<Unit, IOError>",
        doc: "Copy a file.",
    },
    MethodDoc {
        name: "rename",
        signature: "fn rename(from: Text, to: Text) -> Result<Unit, IOError>",
        doc: "Move or rename a file.",
    },
    MethodDoc {
        name: "removeFile",
        signature: "fn removeFile(path: Text) -> Result<Unit, IOError>",
        doc: "Delete a file.",
    },
    MethodDoc {
        name: "removeDir",
        signature: "fn removeDir(path: Text) -> Result<Unit, IOError>",
        doc: "Delete an empty directory.",
    },
    MethodDoc {
        name: "removeDirAll",
        signature: "fn removeDirAll(path: Text) -> Result<Unit, IOError>",
        doc: "Delete a directory and its contents.",
    },
    MethodDoc {
        name: "createDir",
        signature: "fn createDir(path: Text) -> Result<Unit, IOError>",
        doc: "Create one directory.",
    },
    MethodDoc {
        name: "createDirAll",
        signature: "fn createDirAll(path: Text) -> Result<Unit, IOError>",
        doc: "Create directories including missing parents.",
    },
    MethodDoc {
        name: "listDir",
        signature: "fn listDir(path: Text) -> Result<Text[], IOError>",
        doc: "Sorted entry names directly inside a directory.",
    },
    MethodDoc {
        name: "walk",
        signature: "fn walk(path: Text) -> Result<Text[], IOError>",
        doc: "Recursively list files under a directory.",
    },
    MethodDoc {
        name: "isFile",
        signature: "fn isFile(path: Text) -> Bool",
        doc: "True when the path exists and is a file.",
    },
    MethodDoc {
        name: "isDir",
        signature: "fn isDir(path: Text) -> Bool",
        doc: "True when the path exists and is a directory.",
    },
    MethodDoc {
        name: "isReadOnly",
        signature: "fn isReadOnly(path: Text) -> Bool",
        doc: "True when the path is read-only.",
    },
    MethodDoc {
        name: "size",
        signature: "fn size(path: Text) -> Result<Int, IOError>",
        doc: "File size in bytes.",
    },
    MethodDoc {
        name: "modifiedMillis",
        signature: "fn modifiedMillis(path: Text) -> Result<Int, IOError>",
        doc: "Last-modified time in Unix milliseconds.",
    },
    MethodDoc {
        name: "setReadOnly",
        signature: "fn setReadOnly(path: Text, readOnly: Bool) -> Result<Unit, IOError>",
        doc: "Change the read-only permission.",
    },
    MethodDoc {
        name: "openRead",
        signature: "fn openRead(path: Text) -> Result<File, IOError>",
        doc: "Open a buffered reader for a file.",
    },
    MethodDoc {
        name: "openWrite",
        signature: "fn openWrite(path: Text) -> Result<File, IOError>",
        doc: "Open a buffered writer, creating or truncating the file.",
    },
    MethodDoc {
        name: "openAppend",
        signature: "fn openAppend(path: Text) -> Result<File, IOError>",
        doc: "Open a buffered writer that appends to the file.",
    },
];

const ARGS_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "all",
        signature: "fn all() -> Text[]",
        doc: "Every program argument.",
    },
    MethodDoc {
        name: "isEmpty",
        signature: "fn isEmpty() -> Bool",
        doc: "True when there are no arguments.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: Text) -> Bool",
        doc: "True when an argument equals `value`.",
    },
    MethodDoc {
        name: "first",
        signature: "fn first() -> Text?",
        doc: "First argument, or `.None`.",
    },
];

const CLOCK_EXTRA_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "nowSeconds",
        signature: "fn nowSeconds() -> Int",
        doc: "Current Unix time in seconds.",
    },
    MethodDoc {
        name: "monotonicMillis",
        signature: "fn monotonicMillis() -> Int",
        doc: "Monotonic clock in milliseconds.",
    },
    MethodDoc {
        name: "sleep",
        signature: "fn sleep(millis: Int) -> Unit",
        doc: "Pause the current thread; panics on a negative duration.",
    },
];

const ENV_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "get",
        signature: "fn get(name: Text) -> Text?",
        doc: "Environment variable value, or `.None` when unset.",
    },
    MethodDoc {
        name: "getOrElse",
        signature: "fn getOrElse(name: Text, fallback: Text) -> Text",
        doc: "Environment variable value or `fallback`.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(name: Text) -> Bool",
        doc: "True when the environment variable is set.",
    },
    MethodDoc {
        name: "entries",
        signature: "fn entries() -> (Text, Text)[]",
        doc: "All environment variables sorted by name.",
    },
];

const PROCESS_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "run",
        signature: "fn run(program: Text, args: List<Text>) -> Result<ProcessOutput, IOError>",
        doc: "Run a child process and capture its exit code and output.",
    },
    MethodDoc {
        name: "exit",
        signature: "fn exit(code: Int) -> Never",
        doc: "Exit the program with a status code.",
    },
    MethodDoc {
        name: "id",
        signature: "fn id() -> Int",
        doc: "Current process ID.",
    },
];

const SYSTEM_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "osName",
        signature: "fn osName() -> Text",
        doc: "Operating-system name.",
    },
    MethodDoc {
        name: "arch",
        signature: "fn arch() -> Text",
        doc: "CPU architecture name.",
    },
    MethodDoc {
        name: "family",
        signature: "fn family() -> Text",
        doc: "OS family: `unix` or `windows`.",
    },
    MethodDoc {
        name: "pathSeparator",
        signature: "fn pathSeparator() -> Text",
        doc: "Path list separator (`:` or `;`).",
    },
    MethodDoc {
        name: "lineSeparator",
        signature: "fn lineSeparator() -> Text",
        doc: "Line ending (`\\n` or `\\r\\n`).",
    },
    MethodDoc {
        name: "executablePath",
        signature: "fn executablePath() -> Text?",
        doc: "Absolute path of the running executable, or `.None`.",
    },
    MethodDoc {
        name: "currentDir",
        signature: "fn currentDir() -> Result<Text, IOError>",
        doc: "Current working directory.",
    },
    MethodDoc {
        name: "tempDir",
        signature: "fn tempDir() -> Text",
        doc: "System temporary directory.",
    },
];

/// Extra method docs added after the original tables. They live separately so
/// the original tables stay stable while completion and hover include both.
pub fn extra_builtin_methods(type_name: &str) -> &'static [MethodDoc] {
    match type_name {
        "Text" => TEXT_EXTRA_METHODS,
        "Int" => INT_METHODS,
        "Float" => FLOAT_METHODS,
        "Bool" => BOOL_METHODS,
        "Char" => CHAR_METHODS,
        "List" => LIST_EXTRA_METHODS,
        "Map" => MAP_EXTRA_METHODS,
        "Set" => SET_EXTRA_METHODS,
        "Queue" | "Stack" | "Deque" => COLLECTION_EXTRA_METHODS,
        "TextBuilder" => TEXT_BUILDER_EXTRA_METHODS,
        "Option" => OPTION_EXTRA_METHODS,
        "Result" => RESULT_EXTRA_METHODS,
        "Range" => RANGE_EXTRA_METHODS,
        "Iterator" => ITERATOR_METHODS,
        "Regex" => REGEX_METHODS,
        "File" => FILE_METHODS,
        "ArgParser" => ARG_PARSER_METHODS,
        "ParsedArgs" => PARSED_ARGS_METHODS,
        "ProcessOutput" => PROCESS_OUTPUT_METHODS,
        "Fs" => FS_EXTRA_METHODS,
        "Args" => ARGS_EXTRA_METHODS,
        "Clock" => CLOCK_EXTRA_METHODS,
        "Env" => ENV_METHODS,
        "Process" => PROCESS_METHODS,
        "System" => SYSTEM_METHODS,
        "Duration" | "DateTime" | "Database" | "Image" | "BufferedReader" | "BufferedWriter"
        | "AtomicInt" | "TaskQueue" | "Channel" | "Mutex" | "TcpStream" | "TcpListener"
        | "UdpSocket" | "Child" => STDLIB_EXT_METHODS,
        _ => &[],
    }
}

/// Methods of the extended standard-library handle types.
const STDLIB_EXT_METHODS: &[MethodDoc] = &[
    MethodDoc {
        name: "asSeconds",
        signature: "fn asSeconds(self: view Self) -> Int",
        doc: "Duration/DateTime helper in seconds (or duration total seconds).",
    },
    MethodDoc {
        name: "asMillis",
        signature: "fn asMillis(self: view Self) -> Int",
        doc: "Duration in milliseconds.",
    },
    MethodDoc {
        name: "format",
        signature: "fn format(self: view DateTime, pattern: Text) -> Text",
        doc: "Format a date-time with `%Y`, `%m`, `%d`, `%H`, `%M`, `%S` fields.",
    },
    MethodDoc {
        name: "formatIso",
        signature: "fn formatIso(self: view DateTime) -> Text",
        doc: "Format a UTC date-time in ISO-8601 form.",
    },
    MethodDoc {
        name: "readLine",
        signature: "fn readLine(self: mut Self) -> Result<Option<Text>, IOError>",
        doc: "Read one line from a buffered reader.",
    },
    MethodDoc {
        name: "writeLine",
        signature: "fn writeLine(self: mut Self, text: Text) -> Result<Int, IOError>",
        doc: "Write text followed by a line ending.",
    },
    MethodDoc {
        name: "contents",
        signature: "fn contents(self: view Self) -> Text",
        doc: "Return the accumulated text of a memory writer.",
    },
    MethodDoc {
        name: "send",
        signature: "fn send(self: mut Channel<T>, value: T)",
        doc: "Append a value to a channel.",
    },
    MethodDoc {
        name: "recv",
        signature: "fn recv(self: mut Channel<T>) -> Option<T>",
        doc: "Remove the oldest value from a channel.",
    },
    MethodDoc {
        name: "insert",
        signature: "fn insert(self: mut Database, table: Text, row: Json) -> Result<Int, DbError>",
        doc: "Insert a JSON row and return its id.",
    },
    MethodDoc {
        name: "toPpm",
        signature: "fn toPpm(self: view Image) -> List<Int>",
        doc: "Encode an image as binary PPM bytes.",
    },
    MethodDoc {
        name: "toBmp",
        signature: "fn toBmp(self: view Image) -> List<Int>",
        doc: "Encode an image as BMP bytes.",
    },
    MethodDoc {
        name: "getPixel",
        signature: "fn getPixel(self: view Image, x: Int, y: Int) -> Option<List<Int>>",
        doc: "Return `[r, g, b, a]` for one image pixel.",
    },
];

/// Every type has `clone`, because every value has copy semantics.
pub const CLONE: MethodDoc = MethodDoc {
    name: "clone",
    signature: "fn clone() -> Self",
    doc: "Return a copy of the value.",
};

pub fn builtin_methods(type_name: &str) -> &'static [MethodDoc] {
    match type_name {
        "Text" => TEXT_METHODS,
        "List" => LIST_METHODS,
        "Map" => MAP_METHODS,
        "Set" => SET_METHODS,
        "Queue" => QUEUE_METHODS,
        "Stack" => STACK_METHODS,
        "Deque" => DEQUE_METHODS,
        "TextBuilder" => TEXT_BUILDER_METHODS,
        "Option" => OPTION_METHODS,
        "Result" => RESULT_METHODS,
        "Range" => RANGE_METHODS,
        "Json" => JSON_METHODS,
        "Fs" => FS_METHODS,
        "Assets" => ASSETS_METHODS,
        "Args" => ARGS_METHODS,
        "Clock" => CLOCK_METHODS,
        "Stdin" => STDIN_METHODS,
        "Stdout" | "Stderr" => STDOUT_METHODS,
        _ => &[],
    }
}

pub fn builtin_method(type_name: &str, name: &str) -> Option<&'static MethodDoc> {
    builtin_methods(type_name)
        .iter()
        .find(|method| method.name == name)
        .or_else(|| {
            extra_builtin_methods(type_name)
                .iter()
                .find(|method| method.name == name)
        })
        .or_else(|| (name == CLONE.name).then_some(&CLONE))
}

pub fn predeclared(name: &str) -> Option<&'static FunctionDoc> {
    PREDECLARED.iter().find(|function| function.name == name)
}

pub fn path_function(name: &str) -> Option<&'static FunctionDoc> {
    PATH_FUNCTIONS.iter().find(|function| function.name == name)
}

pub fn type_doc(name: &str) -> Option<&'static str> {
    TYPES
        .iter()
        .find(|(type_name, _)| *type_name == name || type_name.starts_with(&format!("{name}<")))
        .map(|(_, doc)| *doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_type_has_a_doc() {
        for name in [
            "Text",
            "List",
            "Map",
            "Set",
            "Queue",
            "Stack",
            "Deque",
            "TextBuilder",
            "Option",
            "Result",
            "Range",
            "Json",
            "Fs",
        ] {
            assert!(type_doc(name).is_some(), "{name}");
            assert!(!builtin_methods(name).is_empty(), "{name}");
        }
    }

    #[test]
    fn new_collections_text_encoding_and_combinators_are_documented() {
        for name in [
            "enqueue", "dequeue", "front", "back", "contains", "values", "clear",
        ] {
            assert!(builtin_method("Queue", name).is_some(), "{name}");
        }
        for name in ["push", "pop", "peek", "values", "contains"] {
            assert!(builtin_method("Stack", name).is_some(), "{name}");
        }
        for name in [
            "pushFront",
            "pushBack",
            "popFront",
            "popBack",
            "front",
            "back",
        ] {
            assert!(builtin_method("Deque", name).is_some(), "{name}");
        }
        for name in [
            "append",
            "appendChar",
            "appendLine",
            "clear",
            "len",
            "isEmpty",
            "build",
        ] {
            assert!(builtin_method("TextBuilder", name).is_some(), "{name}");
        }
        for name in [
            "flatMap", "chunked", "take", "drop", "toSet", "toQueue", "toStack", "toDeque",
        ] {
            assert!(builtin_method("List", name).is_some(), "{name}");
        }
        for name in ["getOrElse", "merge", "mapValues"] {
            assert!(builtin_method("Map", name).is_some(), "{name}");
        }
        for name in ["symmetricDifference", "isSubsetOf", "isSupersetOf"] {
            assert!(builtin_method("Set", name).is_some(), "{name}");
        }
        for name in ["charAt", "codePointAt", "slice", "indexOf", "lastIndexOf"] {
            assert!(builtin_method("Text", name).is_some(), "{name}");
        }
        for name in ["orElse", "unwrapOrElse"] {
            assert!(builtin_method("Option", name).is_some(), "{name}");
        }
        for name in ["ok", "err", "unwrapOrElse", "mapErr"] {
            assert!(builtin_method("Result", name).is_some(), "{name}");
        }
        assert!(builtin_method("Range", "len").is_some());
        for path in [
            "Queue.new",
            "Queue.of",
            "Stack.new",
            "Stack.of",
            "Deque.new",
            "Deque.of",
            "TextBuilder.new",
            "std.text.encodeHex",
            "std.text.decodeHex",
            "std.text.encodeBase64",
            "std.text.decodeBase64",
            "std.text.codePoints",
            "std.text.fromCodePoints",
            "std.text.charAt",
        ] {
            assert!(path_function(path).is_some(), "{path}");
        }
    }

    #[test]
    fn clone_is_available_everywhere() {
        assert!(builtin_method("Int", "clone").is_some());
        assert!(builtin_method("Text", "trim").is_some());
        assert!(builtin_method("Text", "push").is_none());
        assert!(builtin_method("Option", "map").is_some());
        assert!(builtin_method("Result", "andThen").is_some());
        assert!(builtin_method("Range", "contains").is_some());
    }

    #[test]
    fn list_collection_helpers_are_documented() {
        for name in [
            "indexOf",
            "lastIndexOf",
            "first",
            "last",
            "insert",
            "removeAt",
            "remove",
            "reversed",
            "clear",
            "retain",
        ] {
            assert!(builtin_method("List", name).is_some(), "{name}");
        }
        assert_eq!(
            builtin_method("List", "remove").unwrap().signature,
            "fn remove(value: T) -> Bool"
        );
    }

    #[test]
    fn higher_order_collection_helpers_and_sets_are_documented() {
        for name in [
            "any",
            "all",
            "find",
            "findIndex",
            "count",
            "forEach",
            "fold",
            "reduce",
        ] {
            assert!(builtin_method("List", name).is_some(), "{name}");
        }
        for name in ["clear", "containsValue"] {
            assert!(builtin_method("Map", name).is_some(), "{name}");
        }
        for name in [
            "len",
            "isEmpty",
            "contains",
            "insert",
            "remove",
            "clear",
            "values",
            "sorted",
            "union",
            "intersection",
            "difference",
        ] {
            assert!(builtin_method("Set", name).is_some(), "{name}");
        }
        assert!(path_function("Set.new").is_some());
        assert!(path_function("Set.of").is_some());
    }

    #[test]
    fn expanded_stdlib_types_methods_and_namespaces_are_documented() {
        for name in [
            "Env",
            "System",
            "Regex",
            "File",
            "Iterator",
            "ArgParser",
            "ParsedArgs",
            "ProcessOutput",
        ] {
            assert!(type_doc(name).is_some(), "type {name}");
        }
        for name in [
            "next",
            "map",
            "filter",
            "flatMap",
            "take",
            "skip",
            "takeWhile",
            "dropWhile",
            "chain",
            "zip",
            "enumerate",
            "fold",
            "reduce",
            "sum",
            "product",
            "min",
            "max",
            "any",
            "all",
            "find",
            "first",
            "last",
            "count",
            "join",
            "toList",
            "toSet",
            "toQueue",
            "toStack",
            "toDeque",
            "collect",
            "peek",
        ] {
            assert!(
                builtin_method("Iterator", name).is_some(),
                "Iterator.{name}"
            );
        }
        for name in [
            "isMatch",
            "find",
            "findIndex",
            "findAll",
            "replace",
            "split",
            "groupCount",
            "pattern",
        ] {
            assert!(builtin_method("Regex", name).is_some(), "Regex.{name}");
        }
        for name in [
            "readLine",
            "readBytes",
            "write",
            "writeLine",
            "writeBytes",
            "flush",
            "close",
            "isClosed",
        ] {
            assert!(builtin_method("File", name).is_some(), "File.{name}");
        }
        for name in [
            "flag",
            "option",
            "optionAll",
            "positional",
            "positionals",
            "command",
            "commandArgs",
            "help",
        ] {
            assert!(
                builtin_method("ParsedArgs", name).is_some(),
                "ParsedArgs.{name}"
            );
        }
        for name in ["flag", "option", "positional", "command", "parse", "help"] {
            assert!(
                builtin_method("ArgParser", name).is_some(),
                "ArgParser.{name}"
            );
        }
        for name in ["stdout", "stderr", "exitCode"] {
            assert!(
                builtin_method("ProcessOutput", name).is_some(),
                "ProcessOutput.{name}"
            );
        }
        for name in [
            "openRead",
            "openWrite",
            "openAppend",
            "readText",
            "writeText",
            "appendText",
            "readBytes",
            "writeBytes",
            "copy",
            "rename",
            "removeFile",
            "removeDir",
            "removeDirAll",
            "createDir",
            "createDirAll",
            "listDir",
            "walk",
            "size",
            "modifiedMillis",
            "isFile",
            "isDir",
            "setReadOnly",
        ] {
            assert!(builtin_method("Fs", name).is_some(), "Fs.{name}");
        }
        for name in ["get", "getOrElse", "contains", "entries"] {
            assert!(builtin_method("Env", name).is_some(), "Env.{name}");
        }
        for name in ["sleep", "monotonicMillis", "nowMillis"] {
            assert!(builtin_method("Clock", name).is_some(), "Clock.{name}");
        }
        for name in ["run"] {
            assert!(builtin_method("Process", name).is_some(), "Process.{name}");
        }
        for name in ["osName", "arch", "family"] {
            assert!(builtin_method("System", name).is_some(), "System.{name}");
        }
        for path in [
            "std.core.toText",
            "std.core.typeName",
            "std.core.identity",
            "std.core.compare",
            "std.collections.zip",
            "std.collections.enumerate",
            "std.collections.flatten",
            "std.collections.unique",
            "std.collections.groupBy",
            "std.collections.partition",
            "std.collections.binarySearch",
            "std.collections.sort",
            "std.collections.sortBy",
            "std.collections.reverse",
            "std.collections.intersperse",
            "std.data.parseCsv",
            "std.data.formatCsv",
            "std.data.parseToml",
            "std.data.formatToml",
            "std.data.parseXml",
            "std.data.formatXml",
            "std.fs.join",
            "std.fs.normalize",
            "std.fs.resolve",
            "std.fs.extension",
            "std.fs.fileStem",
            "std.fs.isAbsolute",
            "std.fs.components",
            "std.math.log",
            "std.math.fract",
            "std.math.wrap",
            "std.math.roundTo",
            "std.math.approxEqual",
            "std.math.moveTowards",
            "std.math.shuffle",
            "std.math.seed",
            "std.math.randomChoice",
            "std.time.formatIso",
            "std.time.parseIso",
            "std.time.formatDuration",
            "std.time.isLeapYear",
            "std.time.daysInMonth",
            "std.time.fromParts",
            "std.time.startOfDay",
            "std.time.year",
            "std.sys.osName",
            "std.cli.bold",
            "std.cli.colorEnabled",
            "std.cli.table",
            "std.cli.progressBar",
            "std.cli.spinner",
            "std.cli.clearLine",
        ] {
            assert!(path_function(path).is_some(), "path {path}");
        }
        for path in [
            "Regex.new",
            "ArgParser.new",
            "Float.parse",
            "Bool.parse",
            "Json.isValid",
            "Iterator.new",
            "Iterator.of",
        ] {
            assert!(path_function(path).is_some(), "path {path}");
        }
    }
}
