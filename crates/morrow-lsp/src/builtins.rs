//! Documentation for names that are built into the language or the runtime.
//!
//! These tables feed completion and hover for everything the compiler does not
//! declare in the open file: predeclared functions, built-in types, methods and
//! the `Json`, `List` and `Map` constructors.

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
        name: "push",
        signature: "fn push(value: T)",
        doc: "Add one element to the end.",
    },
    MethodDoc {
        name: "pop",
        signature: "fn pop() -> T?",
        doc: "Remove and return the last element.",
    },
    MethodDoc {
        name: "get",
        signature: "fn get(index: Int) -> T?",
        doc: "Element at `index`, or `.None` when out of bounds.",
    },
    MethodDoc {
        name: "contains",
        signature: "fn contains(value: T) -> Bool",
        doc: "True when an equal element is present.",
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
        name: "reverse",
        signature: "fn reverse()",
        doc: "Reverse in place.",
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
        name: "unwrap",
        signature: "fn unwrap() -> T",
        doc: "The value. Panics on `.None`.",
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
        "Option" => OPTION_METHODS,
        "Result" => RESULT_METHODS,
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
        for name in ["Text", "List", "Map", "Option", "Result", "Json", "Fs"] {
            assert!(type_doc(name).is_some(), "{name}");
            assert!(!builtin_methods(name).is_empty(), "{name}");
        }
    }

    #[test]
    fn clone_is_available_everywhere() {
        assert!(builtin_method("Int", "clone").is_some());
        assert!(builtin_method("Text", "trim").is_some());
        assert!(builtin_method("Text", "push").is_none());
    }
}
