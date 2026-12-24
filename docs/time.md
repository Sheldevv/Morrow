# Dates, durations and clocks (`std.time`)

`std.time` treats instants as signed Unix milliseconds and durations as
milliseconds. Calendar math is UTC and uses the proleptic Gregorian calendar.

```morrow
fn main(clock: Clock) throws IOError {
    let stamp = std.time.fromParts(2024, 2, 29, 12, 30, 0)?
    print(std.time.formatIso(stamp))
    print(std.time.parseIso("2024-02-29T12:30:00.000Z")?)
    print(std.time.formatDuration(3_723_000))
    print(clock.nowMillis())
    clock.sleep(10)
    print(clock.monotonicMillis())
}
```

## `std.time` functions

| Function | Result | Behavior |
|---|---|---|
| `std.time.formatIso(millis)` | `Text` | `YYYY-MM-DDTHH:MM:SS.mmmZ` |
| `std.time.parseIso(text)` | `Result<Int, ParseError>` | Parse ISO UTC timestamps with optional milliseconds |
| `std.time.fromParts(year, month, day, hour, minute, second)` | `Result<Int, ParseError>` | Validate fields and build a timestamp |
| `std.time.formatDuration(millis)` | `Text` | Compact human duration such as `1h 2m 3s` |
| `std.time.isLeapYear(year)` | `Bool` | Gregorian leap-year test |
| `std.time.daysInMonth(year, month)` | `Int` | Days in a month (0 for an invalid month) |
| `std.time.startOfDay(millis)` | `Int` | Midnight UTC of that day |
| `std.time.year/month/day/hour/minute/second/millisecond(millis)` | `Int` | UTC calendar field |
| `std.time.weekday(millis)` | `Int` | ISO weekday, Monday = 1 through Sunday = 7 |
| `std.time.dayOfYear(millis)` | `Int` | One-based day of the year |

Parse failures return `ParseError.Invalid` with a reason. Out-of-range fields
in `fromParts` return an error instead of normalizing.

## Clocks

| Capability method | Result | Behavior |
|---|---|---|
| `clock.nowMillis()` | `Int` | Wall-clock Unix milliseconds |
| `clock.nowSeconds()` | `Int` | Wall-clock Unix seconds |
| `clock.monotonicMillis()` | `Int` | Monotonic milliseconds for elapsed timing |
| `clock.sleep(millis)` | `Unit` | Sleep for the given duration |

`Clock.nowMillis` returns `0` in the WebAssembly sandbox. Time-zone databases,
named zones and a dedicated `Duration`/`DateTime` type are not yet implemented;
`std.time` supplies the functions above. Native builds refuse `Clock` with
`N001`. See [examples/time.morrow](../examples/time.morrow).
