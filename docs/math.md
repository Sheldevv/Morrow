# Math, random numbers and noise (`std.math`)

Morrow programs use `std.math` for floating-point math, integer helpers,
seeded random numbers and deterministic noise. Like `std.io`, the helpers are
predeclared: they work with or without `use std.math`, and the qualified forms
such as `std.math.sqrt(...)` also work. A user-declared function with the same
name shadows the unqualified builtin; use `std.math.<name>` to call the
builtin explicitly.

```morrow
use std.math

fn main() {
    print(sqrt(81.0))
    print(gcd(48, 18))
    seed(42)
    print(randomInt(1, 6))
    print(noise(1.25))
}
```

```text
9.0
6
2
0.8167379456514748
```

The math functions are **pure** and can be called from `pure` functions. The
random functions that read or change the generator state are **not pure**:
calling `seed`, `random`, `randomRange`, `randomInt`, `randomBool`,
`randomNormal` or `randomGaussian` in a `pure` function reports `E010`. Noise
functions are pure and do not depend on the generator state.

## Constants

| Constant | Value |
|---|---|
| `PI` / `std.math.PI` | `3.141592653589793` |
| `TAU` / `std.math.TAU` | `6.283185307179586` |
| `E` / `std.math.E` | `2.718281828459045` |

Constants have type `Float`. A user declaration or local with the same name
takes precedence; `std.math.PI` always names the builtin.

## Numeric functions

Morrow numeric literals do not implicitly become `Float`, so pass `4.0`, not
`4`, to a `Float` parameter.

| Function | Result | Behaviour |
|---|---|---|
| `abs(value)` | same as input | Absolute value; accepts `Int` or `Float` |
| `min(a, b)` | same as input | Smaller value; both arguments have the same `Int` or `Float` type |
| `max(a, b)` | same as input | Larger value; both arguments have the same `Int` or `Float` type |
| `clamp(value, min, max)` | same as input | Limit to the inclusive range; all arguments have the same `Int` or `Float` type |
| `sqrt(x)` | `Float` | Square root |
| `cbrt(x)` | `Float` | Cube root |
| `pow(base, exponent)` | `Float` | `base` raised to `exponent` |
| `exp(x)` | `Float` | `e` raised to `x` |
| `ln(x)` | `Float` | Natural logarithm |
| `log2(x)` | `Float` | Base-2 logarithm |
| `log10(x)` | `Float` | Base-10 logarithm |
| `sin(x)`, `cos(x)`, `tan(x)` | `Float` | Trigonometric functions; angles in radians |
| `asin(x)`, `acos(x)`, `atan(x)` | `Float` | Inverse trigonometric functions in radians |
| `atan2(y, x)` | `Float` | Angle in radians from the positive x axis to `(x, y)` |
| `sinh(x)`, `cosh(x)`, `tanh(x)` | `Float` | Hyperbolic functions |
| `floor(x)`, `ceil(x)`, `round(x)`, `trunc(x)` | `Float` | Integer-valued `Float`; `round` rounds halves away from zero |
| `hypot(x, y)` | `Float` | `sqrt(x*x + y*y)` |
| `sign(x)` | `Float` | `-1.0`, `0.0` or `1.0`; preserves NaN and signed zero |
| `lerp(a, b, t)` | `Float` | `a + (b - a) * t` |
| `inverseLerp(a, b, value)` | `Float` | Position of `value` between `a` and `b`; returns `0.0` when `a == b` |
| `remap(value, inMin, inMax, outMin, outMax)` | `Float` | Map a value from one interval to another |
| `smoothstep(edge0, edge1, x)` | `Float` | Smooth Hermite interpolation, clamped to `0..1` |
| `degrees(x)` / `radians(x)` | `Float` | Convert radians to degrees or degrees to radians |
| `isNaN(x)` | `Bool` | True when `x` is NaN |
| `isInfinite(x)` | `Bool` | True when `x` is positive or negative infinity |

`floor`, `ceil`, `round` and `trunc` keep the `Float` type. Use `as Int` or
`Int` conversion when an integer is needed.

## Integer helpers

| Function | Result | Behaviour |
|---|---|---|
| `gcd(a, b)` | `Int` | Greatest common divisor; the result is non-negative and panics if it cannot fit in `Int` |
| `lcm(a, b)` | `Int` | Least common multiple; `0` when either argument is `0`; panics on `Int` overflow |
| `isPrime(n)` | `Bool` | True when `n` is a prime integer |
| `factorial(n)` | `Int` | Factorial for `n` from `0` to `20`; panics outside that range |

## Random numbers

The generator is deterministic SplitMix64. Each program run starts from a fresh
seed, so runs give different values. `seed(value)` resets the state to `value`.
The same seed and the same sequence of calls give the same results in the
interpreter, bytecode VM, fused executables and the native backend. Set the seed
to reproduce a sequence:

```morrow
seed(42)
let a = random()
seed(42)
assert(random() == a)
```

The generator state is shared by the whole program. Noise functions never read
or change it.

| Function | Result | Behaviour |
|---|---|---|
| `seed(seed: Int)` | `Unit` | Reset generator state |
| `random()` | `Float` | Uniform value in `[0, 1)` |
| `randomRange(min, max)` | `Float` | Uniform value in `[min, max)`; panics when `min > max` |
| `randomInt(min, max)` | `Int` | Uniform integer in the inclusive range `min..=max`; panics when `min > max` |
| `randomBool()` | `Bool` | Random boolean |
| `randomGaussian()` | `Float` | Normal distribution with mean `0.0` and standard deviation `1.0` |
| `randomNormal(mean, stddev)` | `Float` | Normal distribution with the given mean and standard deviation |

`randomGaussian()` and `randomNormal()` use the Box-Muller transform and consume
two generator steps per result.

## Noise

Noise functions are deterministic hash-based functions of their coordinates.
They do not use the random seed, so they are safe in `pure` functions and give
the same result in every execution model.

| Function | Result | Range | Behaviour |
|---|---|---|---|
| `noise(x)` | `Float` | `[0, 1]` | Smooth 1D value noise |
| `noise2(x, y)` | `Float` | `[0, 1]` | Smooth 2D value noise |
| `perlin(x)` | `Float` | about `[-1, 1]` | 1D gradient noise |
| `perlin2(x, y)` | `Float` | about `[-1, 1]` | 2D gradient noise |
| `fbm1(x, octaves = 4)` | `Float` | about `[0, 1]` | Fractal 1D value noise; `octaves` is `1..16` |
| `fbm(x, y, octaves = 4)` | `Float` | about `[0, 1]` | Fractal 2D value noise; `octaves` is `1..16` |

`fbm` sums octaves with amplitude `0.5`, frequency `2.0` and returns the
weighted average. An `octaves` value outside `1..16` panics. Non-finite inputs
to noise functions produce non-finite or implementation-defined results; pass
finite coordinates for stable output.

## Execution models and errors

`std.math` works in the interpreter, bytecode VM, standalone `.mbc` images,
`--fused` executables and the native C backend with matching results for the
supported API. The website playground (WebAssembly) also includes it. Calling
a `std.math` helper with a wrong argument type reports `T030`; a wrong argument
count reports `T031`; an unknown helper reports `T011`. Runtime range failures
(`factorial`, `fbm`/`fbm1` octaves, `randomRange`, `randomInt`, and integer
overflow in `gcd`/`lcm`/`abs`) panic with exit code 101 and a message that names
the helper.

## Additional numeric and random helpers

`std.math` adds `log(value, base)`, `fract(value)`, `wrap(value, low, high)`,
`roundTo(value, digits)`, `approxEqual(a, b, tolerance)`,
`moveTowards(current, target, maxDelta)`, `shuffle(list)` and
`randomChoice(list)`. `seed(value)` continues to make random helpers
deterministic. `Float.toInt`, `roundToInt`, `floorToInt` and `ceilToInt` return
`Option<Int>` (`.None` for NaN or out-of-range values); `sqrt`, `abs`, `min`,
`max`, `clamp`, `log` and the other pure helpers remain callable from `pure`
functions. `randomChoice` on an empty list panics; `shuffle` returns a new
list and leaves the input unchanged.
