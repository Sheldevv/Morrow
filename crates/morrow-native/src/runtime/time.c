/* Morrow native runtime: Duration, DateTime, std.time and std.sys helpers.
 *
 * Mirrors crates/morrow-interpreter/src/time_support.rs and the time/sys
 * sections of stdlib_ext.rs, stdlib_sys.rs and host_sys.rs. Duration values
 * are signed nanoseconds; DateTime values are milliseconds since the Unix
 * epoch plus a fixed UTC offset in minutes. Calendar math is proleptic
 * Gregorian and UTC-only (no time-zone database). All functions are static
 * and prefixed m_rt_ so they can be concatenated after runtime/core.c.
 */

#include <errno.h>
#include <stdarg.h>
#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#elif defined(__APPLE__)
#include <mach-o/dyld.h>
#endif

#ifndef _WIN32
/* With -std=c11 strict, POSIX prototypes are hidden by glibc headers.
 * core.c already included <unistd.h> and <time.h>, so declare what is used. */
extern int getpid(void);
extern int chdir(const char *);
extern char *getcwd(char *, size_t);
extern ssize_t readlink(const char *, char *, size_t);
extern long sysconf(int);
extern int clock_gettime(int, struct timespec *);
extern int nanosleep(const struct timespec *, struct timespec *);
extern int setenv(const char *, const char *, int);
extern int unsetenv(const char *);
#if defined(__linux__)
#define M_RT_SC_NPROCESSORS_ONLN 84
#define M_RT_CLOCK_MONOTONIC_ID 1
#elif defined(__APPLE__)
#define M_RT_SC_NPROCESSORS_ONLN 58
#define M_RT_CLOCK_MONOTONIC_ID 6
#elif defined(__FreeBSD__)
#define M_RT_SC_NPROCESSORS_ONLN 58
#define M_RT_CLOCK_MONOTONIC_ID 4
#else
#define M_RT_SC_NPROCESSORS_ONLN -1
#define M_RT_CLOCK_MONOTONIC_ID 1
#endif
#endif

#define M_RT_MILLIS_PER_SECOND INT64_C(1000)
#define M_RT_MILLIS_PER_MINUTE INT64_C(60000)
#define M_RT_MILLIS_PER_HOUR INT64_C(3600000)
#define M_RT_MILLIS_PER_DAY INT64_C(86400000)
#define M_RT_NANOS_PER_MILLI INT64_C(1000000)
#define M_RT_NANOS_PER_SECOND INT64_C(1000000000)
#define M_RT_DAYS_PER_ERA INT64_C(146097)

/* ------------------------------------------------------------------ */
/* Saturating and checked integer helpers                              */
/* ------------------------------------------------------------------ */

static int64_t m_rt_sat_add(int64_t a, int64_t b) {
    if (b > 0 && a > INT64_MAX - b) return INT64_MAX;
    if (b < 0 && a < INT64_MIN - b) return INT64_MIN;
    return a + b;
}

static int64_t m_rt_sat_sub(int64_t a, int64_t b) {
    if (b < 0 && a > INT64_MAX + b) return INT64_MAX;
    if (b > 0 && a < INT64_MIN + b) return INT64_MIN;
    return a - b;
}

static int64_t m_rt_sat_mul(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_mul_overflow(a, b, &result)) {
        return ((a > 0) == (b > 0)) ? INT64_MAX : INT64_MIN;
    }
    return result;
}

static int64_t m_rt_sat_abs(int64_t value) {
    if (value == INT64_MIN) return INT64_MAX;
    return value < 0 ? -value : value;
}

static int64_t m_rt_sat_neg(int64_t value) {
    if (value == INT64_MIN) return INT64_MAX;
    return -value;
}

static bool m_rt_add_checked(int64_t a, int64_t b, int64_t *out) {
    int64_t result;
    if (__builtin_add_overflow(a, b, &result)) return false;
    *out = result;
    return true;
}

static bool m_rt_sub_checked(int64_t a, int64_t b, int64_t *out) {
    int64_t result;
    if (__builtin_sub_overflow(a, b, &result)) return false;
    *out = result;
    return true;
}

static bool m_rt_mul_checked(int64_t a, int64_t b, int64_t *out) {
    int64_t result;
    if (__builtin_mul_overflow(a, b, &result)) return false;
    *out = result;
    return true;
}

/* Rust float-to-integer `as`: truncates toward zero and saturates. */
static int64_t m_rt_f64_to_i64_sat(double value) {
    if (isnan(value)) return 0;
    if (value >= 9223372036854775808.0) return INT64_MAX;
    if (value <= -9223372036854775808.0) return INT64_MIN;
    return (int64_t)value;
}

/* Euclidean division/remainder with a positive divisor (Rust div_euclid). */
static int64_t m_rt_floor_div(int64_t a, int64_t b) {
    int64_t q = a / b;
    int64_t r = a % b;
    if (r != 0 && r < 0) q--;
    return q;
}

static int64_t m_rt_floor_mod(int64_t a, int64_t b) {
    int64_t r = a % b;
    if (r != 0 && r < 0) r += b;
    return r;
}

/* ------------------------------------------------------------------ */
/* Civil calendar (Howard Hinnant's proleptic Gregorian algorithms)    */
/* ------------------------------------------------------------------ */

static bool m_rt_is_leap_year(int64_t year) {
    return (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
}

static int64_t m_rt_days_in_month(int64_t year, int64_t month) {
    switch (month) {
        case 1:
        case 3:
        case 5:
        case 7:
        case 8:
        case 10:
        case 12:
            return 31;
        case 4:
        case 6:
        case 9:
        case 11:
            return 30;
        case 2:
            return m_rt_is_leap_year(year) ? 29 : 28;
        default:
            return 0;
    }
}

static void m_rt_civil_from_days(int64_t days, int64_t *out_year, int64_t *out_month,
                                 int64_t *out_day) {
    int64_t z = days + INT64_C(719468);
    int64_t era = (z >= 0 ? z : z - (M_RT_DAYS_PER_ERA - 1)) / M_RT_DAYS_PER_ERA;
    int64_t doe = z - era * M_RT_DAYS_PER_ERA; /* [0, 146096] */
    int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; /* [0, 399] */
    int64_t y = yoe + era * 400;
    int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100); /* [0, 365] */
    int64_t mp = (5 * doy + 2) / 153;                      /* [0, 11] */
    int64_t day = doy - (153 * mp + 2) / 5 + 1;            /* [1, 31] */
    int64_t month = mp < 10 ? mp + 3 : mp - 9;             /* [1, 12] */
    int64_t year = month <= 2 ? y + 1 : y;
    if (out_year) *out_year = year;
    if (out_month) *out_month = month;
    if (out_day) *out_day = day;
}

/* Convert a civil date into days since 1970-01-01. Returns false for an
 * invalid date or a result outside int64. */
static bool m_rt_days_from_civil(int64_t year, int64_t month, int64_t day, int64_t *out_days) {
    if (month < 1 || month > 12) return false;
    if (day < 1 || day > m_rt_days_in_month(year, month)) return false;
    int64_t y = year;
    if (month <= 2) {
        if (!m_rt_sub_checked(year, 1, &y)) return false;
    }
    int64_t era = m_rt_floor_div(y, 400);
    int64_t yoe = m_rt_floor_mod(y, 400); /* [0, 399] */
    int64_t m = month;
    int64_t doy = (153 * (m > 2 ? m - 3 : m + 9) + 2) / 5 + (day - 1);
    int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    int64_t era_days;
    if (!m_rt_mul_checked(era, M_RT_DAYS_PER_ERA, &era_days)) return false;
    int64_t days;
    if (!m_rt_add_checked(era_days, doe, &days)) return false;
    if (!m_rt_sub_checked(days, INT64_C(719468), &days)) return false;
    *out_days = days;
    return true;
}

/* ISO weekday for days since 1970-01-01: 1 = Monday .. 7 = Sunday. */
static int64_t m_rt_weekday_from_days(int64_t days) {
    return m_rt_floor_mod(days + 3, 7) + 1;
}

static void m_rt_buf_push_i64(MBuf *out, int64_t value) {
    char buffer[32];
    int length = snprintf(buffer, sizeof buffer, "%" PRId64, value);
    if (length > 0) m_buf_push(out, buffer, (size_t)length);
}

static void m_rt_buf_push_u64(MBuf *out, uint64_t value) {
    char buffer[32];
    int length = snprintf(buffer, sizeof buffer, "%" PRIu64, value);
    if (length > 0) m_buf_push(out, buffer, (size_t)length);
}

static void m_rt_buf_push_pad(MBuf *out, int64_t value, int width) {
    char buffer[64];
    int length = snprintf(buffer, sizeof buffer, "%0*" PRId64, width, value);
    if (length > 0) m_buf_push(out, buffer, (size_t)length);
}

/* time_support::format_year: 0..=9999 use four digits, negative years use
 * `-` plus at least four digits, larger years carry a leading `+`. */
static void m_rt_buf_push_year(MBuf *out, int64_t year) {
    char buffer[48];
    int length;
    if (year >= 0 && year <= 9999) {
        length = snprintf(buffer, sizeof buffer, "%04" PRId64, year);
    } else if (year < 0) {
        uint64_t magnitude = (uint64_t)(-(year + 1)) + 1u;
        length = snprintf(buffer, sizeof buffer, "-%04" PRIu64, magnitude);
    } else {
        length = snprintf(buffer, sizeof buffer, "+%" PRId64, year);
    }
    if (length > 0) m_buf_push(out, buffer, (size_t)length);
}

static void m_rt_time_set_error(MStr **error, const char *message) {
    if (error) *error = m_text(message);
}

static void m_rt_time_set_error_fmt(MStr **error, const char *format, ...) {
    if (!error) return;
    char buffer[256];
    va_list arguments;
    va_start(arguments, format);
    int length = vsnprintf(buffer, sizeof buffer, format, arguments);
    va_end(arguments);
    if (length < 0) length = 0;
    if ((size_t)length >= sizeof buffer) length = (int)sizeof buffer - 1;
    *error = m_text_n(buffer, (size_t)length);
}

/* ------------------------------------------------------------------ */
/* ISO 8601 formatting and parsing                                     */
/* ------------------------------------------------------------------ */

static MStr *m_rt_format_iso(int64_t millis) {
    int64_t days = m_rt_floor_div(millis, M_RT_MILLIS_PER_DAY);
    int64_t in_day = m_rt_floor_mod(millis, M_RT_MILLIS_PER_DAY);
    int64_t year, month, day;
    m_rt_civil_from_days(days, &year, &month, &day);
    int64_t hour = in_day / M_RT_MILLIS_PER_HOUR;
    int64_t minute = (in_day % M_RT_MILLIS_PER_HOUR) / M_RT_MILLIS_PER_MINUTE;
    int64_t second = (in_day % M_RT_MILLIS_PER_MINUTE) / M_RT_MILLIS_PER_SECOND;
    int64_t millisecond = in_day % M_RT_MILLIS_PER_SECOND;
    MBuf out = {0};
    m_rt_buf_push_year(&out, year);
    char tail[64];
    int length = snprintf(tail, sizeof tail, "-%02" PRId64 "-%02" PRId64 "T%02" PRId64 ":%02" PRId64
                          ":%02" PRId64 ".%03" PRId64 "Z",
                          month, day, hour, minute, second, millisecond);
    if (length > 0) m_buf_push(&out, tail, (size_t)length);
    return m_buf_text(&out);
}

static bool m_rt_parse_digits(const uint8_t *bytes, size_t len, size_t *pos, size_t count,
                              const char *label, int64_t *out, MStr **error) {
    if (*pos + count > len) {
        m_rt_time_set_error_fmt(error, "expected %s", label);
        return false;
    }
    int64_t value = 0;
    for (size_t index = 0; index < count; index++) {
        uint8_t byte = bytes[*pos + index];
        if (byte < '0' || byte > '9') {
            m_rt_time_set_error_fmt(error, "expected %s", label);
            return false;
        }
        if (!m_rt_mul_checked(value, 10, &value) ||
            !m_rt_add_checked(value, (int64_t)(byte - '0'), &value)) {
            m_rt_time_set_error_fmt(error, "%s is out of range", label);
            return false;
        }
    }
    *pos += count;
    *out = value;
    return true;
}

static bool m_rt_parse_iso_ex(MStr *text, int64_t *out_millis, MStr **error) {
    if (text->len == 0) {
        m_rt_time_set_error(error, "empty date text");
        return false;
    }
    for (size_t index = 0; index < text->len; index++) {
        if ((unsigned char)text->data[index] >= 0x80) {
            m_rt_time_set_error(error, "date text must be ASCII");
            return false;
        }
    }
    const uint8_t *bytes = (const uint8_t *)text->data;
    size_t len = text->len;
    size_t pos = 0;

    bool negative_year = false;
    if (bytes[pos] == '-') {
        negative_year = true;
        pos++;
    } else if (bytes[pos] == '+') {
        pos++;
    }
    size_t year_start = pos;
    while (pos < len && bytes[pos] >= '0' && bytes[pos] <= '9') pos++;
    size_t year_digits = pos - year_start;
    if (year_digits < 4) {
        m_rt_time_set_error(error, "expected a four-digit year");
        return false;
    }
    int64_t year = 0;
    for (size_t index = year_start; index < pos; index++) {
        if (!m_rt_mul_checked(year, 10, &year) ||
            !m_rt_add_checked(year, (int64_t)(bytes[index] - '0'), &year)) {
            m_rt_time_set_error(error, "year is out of range");
            return false;
        }
    }
    if (negative_year) {
        if (!m_rt_sub_checked(0, year, &year)) {
            m_rt_time_set_error(error, "year is out of range");
            return false;
        }
    }
    if (pos >= len || bytes[pos] != '-') {
        m_rt_time_set_error(error, "expected `-` after the year");
        return false;
    }
    pos++;
    int64_t month = 0;
    if (!m_rt_parse_digits(bytes, len, &pos, 2, "month", &month, error)) return false;
    if (pos >= len || bytes[pos] != '-') {
        m_rt_time_set_error(error, "expected `-` after the month");
        return false;
    }
    pos++;
    int64_t day = 0;
    if (!m_rt_parse_digits(bytes, len, &pos, 2, "day", &day, error)) return false;
    if (month < 1 || month > 12 || day == 0 || day > m_rt_days_in_month(year, month)) {
        m_rt_time_set_error_fmt(error, "invalid date %04" PRId64 "-%02" PRId64 "-%02" PRId64,
                                year, month, day);
        return false;
    }
    int64_t days = 0;
    if (!m_rt_days_from_civil(year, month, day, &days)) {
        m_rt_time_set_error(error, "date is out of range");
        return false;
    }

    if (pos == len) {
        int64_t millis;
        if (!m_rt_mul_checked(days, M_RT_MILLIS_PER_DAY, &millis)) {
            m_rt_time_set_error(error, "date is out of range");
            return false;
        }
        *out_millis = millis;
        return true;
    }

    if (!(bytes[pos] == 'T' || bytes[pos] == 't' || bytes[pos] == ' ')) {
        m_rt_time_set_error(error, "expected `T` between the date and time");
        return false;
    }
    pos++;
    int64_t hour = 0;
    if (!m_rt_parse_digits(bytes, len, &pos, 2, "hour", &hour, error)) return false;
    if (pos >= len || bytes[pos] != ':') {
        m_rt_time_set_error(error, "expected `:` after the hour");
        return false;
    }
    pos++;
    int64_t minute = 0;
    if (!m_rt_parse_digits(bytes, len, &pos, 2, "minute", &minute, error)) return false;
    if (pos >= len || bytes[pos] != ':') {
        m_rt_time_set_error(error, "expected `:` after the minute");
        return false;
    }
    pos++;
    int64_t second = 0;
    if (!m_rt_parse_digits(bytes, len, &pos, 2, "second", &second, error)) return false;
    if (hour < 0 || hour > 23 || minute < 0 || minute > 59 || second < 0 || second > 59) {
        m_rt_time_set_error(error, "invalid time of day");
        return false;
    }

    int64_t millisecond = 0;
    if (pos < len && bytes[pos] == '.') {
        pos++;
        size_t fraction_start = pos;
        while (pos < len && bytes[pos] >= '0' && bytes[pos] <= '9') pos++;
        size_t digits = pos - fraction_start;
        if (digits == 0) {
            m_rt_time_set_error(error, "expected digits after `.`");
            return false;
        }
        if (digits > 9) {
            m_rt_time_set_error(error, "fraction has more than nine digits");
            return false;
        }
        int64_t scale = 100;
        for (size_t index = 0; index < 3; index++) {
            int64_t digit = index < digits ? (int64_t)(bytes[fraction_start + index] - '0') : 0;
            millisecond += digit * scale;
            scale /= 10;
        }
    }

    int64_t offset_minutes = 0;
    if (pos < len) {
        if (bytes[pos] == 'Z' || bytes[pos] == 'z') {
            pos++;
        } else if (bytes[pos] == '+' || bytes[pos] == '-') {
            int64_t sign = bytes[pos] == '+' ? 1 : -1;
            pos++;
            int64_t offset_hour = 0;
            if (!m_rt_parse_digits(bytes, len, &pos, 2, "offset hour", &offset_hour, error)) {
                return false;
            }
            if (pos >= len || bytes[pos] != ':') {
                m_rt_time_set_error(error, "expected `:` in the offset");
                return false;
            }
            pos++;
            int64_t offset_minute = 0;
            if (!m_rt_parse_digits(bytes, len, &pos, 2, "offset minute", &offset_minute, error)) {
                return false;
            }
            if (offset_hour < 0 || offset_hour > 23 || offset_minute < 0 ||
                offset_minute > 59) {
                m_rt_time_set_error(error, "invalid UTC offset");
                return false;
            }
            offset_minutes = sign * (offset_hour * 60 + offset_minute);
        } else {
            m_rt_time_set_error(error, "unexpected text after the time");
            return false;
        }
    }
    if (pos != len) {
        m_rt_time_set_error(error, "unexpected text after the time");
        return false;
    }

    /* Compute in 128 bits like the interpreter: the final timestamp can fit
     * in int64 even when days * MILLIS_PER_DAY alone does not (e.g. i64::MIN). */
    __int128 local = (__int128)days * M_RT_MILLIS_PER_DAY +
                     (__int128)hour * M_RT_MILLIS_PER_HOUR +
                     (__int128)minute * M_RT_MILLIS_PER_MINUTE +
                     (__int128)second * M_RT_MILLIS_PER_SECOND + (__int128)millisecond;
    __int128 utc = local - (__int128)offset_minutes * M_RT_MILLIS_PER_MINUTE;
    if (utc < (__int128)INT64_MIN || utc > (__int128)INT64_MAX) {
        m_rt_time_set_error(error, "timestamp is out of range");
        return false;
    }
    *out_millis = (int64_t)utc;
    return true;
}

static bool m_rt_parse_iso(MStr *text, int64_t *out_millis) {
    return m_rt_parse_iso_ex(text, out_millis, NULL);
}

/* ------------------------------------------------------------------ */
/* std.time millisecond helpers                                        */
/* ------------------------------------------------------------------ */

static MStr *m_rt_format_duration(int64_t millis) {
    bool negative = millis < 0;
    uint64_t total = negative ? (uint64_t)(-(millis + 1)) + 1u : (uint64_t)millis;
    MBuf out = {0};
    if (negative) m_buf_push(&out, "-", 1);
    if (total < (uint64_t)M_RT_MILLIS_PER_SECOND) {
        m_rt_buf_push_u64(&out, total);
        m_buf_push(&out, "ms", 2);
        return m_buf_text(&out);
    }
    uint64_t days = total / (uint64_t)M_RT_MILLIS_PER_DAY;
    uint64_t hours = (total % (uint64_t)M_RT_MILLIS_PER_DAY) / (uint64_t)M_RT_MILLIS_PER_HOUR;
    uint64_t minutes = (total % (uint64_t)M_RT_MILLIS_PER_HOUR) / (uint64_t)M_RT_MILLIS_PER_MINUTE;
    uint64_t seconds = (total % (uint64_t)M_RT_MILLIS_PER_MINUTE) / (uint64_t)M_RT_MILLIS_PER_SECOND;
    uint64_t remainder = total % (uint64_t)M_RT_MILLIS_PER_SECOND;
    char parts[4][48];
    int count = 0;
    snprintf(parts[count++], sizeof parts[0], "%" PRIu64 "d", days);
    snprintf(parts[count++], sizeof parts[0], "%" PRIu64 "h", hours);
    snprintf(parts[count++], sizeof parts[0], "%" PRIu64 "m", minutes);
    snprintf(parts[count++], sizeof parts[0], "%" PRIu64 "s", seconds);
    int first = 0;
    int last = count; /* exclusive */
    while (last - first > 1 && parts[first][0] == '0') first++;
    while (last - first > 1 && parts[last - 1][0] == '0') last--;
    for (int index = first; index < last; index++) {
        if (index > first) m_buf_push(&out, " ", 1);
        m_buf_push(&out, parts[index], strlen(parts[index]));
    }
    if (remainder > 0) {
        char tail[48];
        int length = snprintf(tail, sizeof tail, " %" PRIu64 "ms", remainder);
        if (length > 0) m_buf_push(&out, tail, (size_t)length);
    }
    return m_buf_text(&out);
}

/* Extract a part of a UTC timestamp by name, as time_support::part. */
static int64_t m_rt_time_part(int64_t millis, const char *which) {
    if (!which) return 0;
    int64_t total_seconds = m_rt_floor_div(millis, M_RT_MILLIS_PER_SECOND);
    int64_t millisecond = m_rt_floor_mod(millis, M_RT_MILLIS_PER_SECOND);
    int64_t days = m_rt_floor_div(total_seconds, 86400);
    int64_t seconds_in_day = m_rt_floor_mod(total_seconds, 86400);
    if (strcmp(which, "year") == 0 || strcmp(which, "month") == 0 ||
        strcmp(which, "day") == 0 || strcmp(which, "dayOfYear") == 0) {
        int64_t year, month, day;
        m_rt_civil_from_days(days, &year, &month, &day);
        if (strcmp(which, "year") == 0) return year;
        if (strcmp(which, "month") == 0) return month;
        if (strcmp(which, "day") == 0) return day;
        int64_t start = 0;
        if (!m_rt_days_from_civil(year, 1, 1, &start)) return 1;
        return days - start + 1;
    }
    if (strcmp(which, "hour") == 0) return seconds_in_day / 3600;
    if (strcmp(which, "minute") == 0) return (seconds_in_day % 3600) / 60;
    if (strcmp(which, "second") == 0) return seconds_in_day % 60;
    if (strcmp(which, "millisecond") == 0) return millisecond;
    if (strcmp(which, "weekday") == 0) return m_rt_weekday_from_days(days);
    return 0;
}

static int64_t m_rt_start_of_day(int64_t millis) {
    int64_t days = m_rt_floor_div(millis, M_RT_MILLIS_PER_DAY);
    return days * M_RT_MILLIS_PER_DAY;
}

/* std.time.fromParts / std.time.dateTimeFromParts shared conversion. */
static bool m_rt_time_from_parts(int64_t year, int64_t month, int64_t day, int64_t hour,
                                 int64_t minute, int64_t second, int64_t *out_millis,
                                 MStr **error) {
    bool valid_month = month >= 1 && month <= 12;
    bool valid_day =
        valid_month && day >= 1 && day <= m_rt_days_in_month(year, month);
    bool valid_time = hour >= 0 && hour <= 23 && minute >= 0 && minute <= 59 && second >= 0 &&
                      second <= 59;
    if (!valid_day || !valid_time) {
        m_rt_time_set_error_fmt(error, "invalid date or time: %" PRId64 "-%" PRId64 "-%" PRId64
                                       " %" PRId64 ":%" PRId64 ":%" PRId64,
                                year, month, day, hour, minute, second);
        return false;
    }
    int64_t days = 0;
    if (!m_rt_days_from_civil(year, month, day, &days)) {
        m_rt_time_set_error(error, "invalid date");
        return false;
    }
    __int128 value = (__int128)days * M_RT_MILLIS_PER_DAY +
                     (__int128)hour * M_RT_MILLIS_PER_HOUR +
                     (__int128)minute * M_RT_MILLIS_PER_MINUTE +
                     (__int128)second * M_RT_MILLIS_PER_SECOND;
    if (value < (__int128)INT64_MIN || value > (__int128)INT64_MAX) {
        m_rt_time_set_error(error, "timestamp is out of range");
        return false;
    }
    *out_millis = (int64_t)value;
    return true;
}

/* ------------------------------------------------------------------ */
/* DateTime                                                            */
/* ------------------------------------------------------------------ */

typedef struct MDateTime {
    int64_t millis;
    int32_t offset_minutes;
} MDateTime;

typedef struct MDateTimeParts {
    int64_t year;
    int64_t month;
    int64_t day;
    int64_t hour;
    int64_t minute;
    int64_t second;
    int64_t millisecond;
    int64_t weekday;
} MDateTimeParts;

static MDateTimeParts m_rt_datetime_local_parts(int64_t millis, int32_t offset_minutes) {
    int64_t shifted = m_rt_sat_add(millis, (int64_t)offset_minutes * M_RT_MILLIS_PER_MINUTE);
    int64_t day_millis = m_rt_floor_mod(shifted, M_RT_MILLIS_PER_DAY);
    int64_t days = m_rt_floor_div(shifted, M_RT_MILLIS_PER_DAY);
    MDateTimeParts parts;
    m_rt_civil_from_days(days, &parts.year, &parts.month, &parts.day);
    parts.hour = day_millis / M_RT_MILLIS_PER_HOUR;
    parts.minute = (day_millis % M_RT_MILLIS_PER_HOUR) / M_RT_MILLIS_PER_MINUTE;
    parts.second = (day_millis % M_RT_MILLIS_PER_MINUTE) / M_RT_MILLIS_PER_SECOND;
    parts.millisecond = day_millis % M_RT_MILLIS_PER_SECOND;
    parts.weekday = m_rt_weekday_from_days(days);
    return parts;
}

static int64_t m_rt_datetime_day_of_year(int64_t millis, int32_t offset_minutes) {
    int64_t shifted = m_rt_sat_add(millis, (int64_t)offset_minutes * M_RT_MILLIS_PER_MINUTE);
    int64_t days = m_rt_floor_div(shifted, M_RT_MILLIS_PER_DAY);
    int64_t year, month, day;
    m_rt_civil_from_days(days, &year, &month, &day);
    int64_t start = 0;
    if (!m_rt_days_from_civil(year, 1, 1, &start)) start = days;
    return days - start + 1;
}

static MDateTime m_rt_datetime_epoch(void) {
    MDateTime value;
    value.millis = 0;
    value.offset_minutes = 0;
    return value;
}

static MDateTime m_rt_datetime_from_millis(int64_t millis) {
    MDateTime value;
    value.millis = millis;
    value.offset_minutes = 0;
    return value;
}

static MDateTime m_rt_datetime_with_offset(MDateTime dt, int32_t offset_minutes) {
    dt.offset_minutes = offset_minutes;
    return dt;
}

static MDateTime m_rt_datetime_to_utc(MDateTime dt) {
    dt.offset_minutes = 0;
    return dt;
}

static bool m_rt_datetime_from_parts(int64_t year, int64_t month, int64_t day, int64_t hour,
                                     int64_t minute, int64_t second, MDateTime *out,
                                     MStr **error) {
    int64_t millis = 0;
    if (!m_rt_time_from_parts(year, month, day, hour, minute, second, &millis, error)) {
        return false;
    }
    out->millis = millis;
    out->offset_minutes = 0;
    return true;
}

static int32_t m_rt_parse_offset_minutes(const uint8_t *bytes, size_t len) {
    if (len < 6) return 0;
    const uint8_t *tail = bytes + len - 6;
    int sign;
    if (tail[0] == '+') {
        sign = 1;
    } else if (tail[0] == '-') {
        sign = -1;
    } else {
        return 0;
    }
    if (tail[3] != ':') return 0;
    int hours = 0;
    int minutes = 0;
    for (int index = 1; index <= 2; index++) {
        if (tail[index] < '0' || tail[index] > '9') return 0;
        hours = hours * 10 + (tail[index] - '0');
    }
    for (int index = 4; index <= 5; index++) {
        if (tail[index] < '0' || tail[index] > '9') return 0;
        minutes = minutes * 10 + (tail[index] - '0');
    }
    return sign * (hours * 60 + minutes);
}

static MStr *m_rt_ascii_trim(MStr *text) {
    size_t start = 0;
    size_t end = text->len;
    while (start < end && m_is_space(text->data[start])) start++;
    while (end > start && m_is_space(text->data[end - 1])) end--;
    return m_text_n(text->data + start, end - start);
}

static bool m_rt_datetime_parse_ex(MStr *text, bool date_only, MDateTime *out, MStr **error) {
    MStr *trimmed = m_rt_ascii_trim(text);
    if (date_only) {
        bool has_t = false;
        for (size_t index = 0; index < trimmed->len; index++) {
            if (trimmed->data[index] == 'T') {
                has_t = true;
                break;
            }
        }
        if (has_t) {
            m_rt_time_set_error(error, "parseDate expects only a date (YYYY-MM-DD)");
            return false;
        }
    }
    int64_t millis = 0;
    if (!m_rt_parse_iso_ex(trimmed, &millis, error)) return false;
    out->millis = millis;
    out->offset_minutes =
        m_rt_parse_offset_minutes((const uint8_t *)trimmed->data, trimmed->len);
    return true;
}

static bool m_rt_datetime_parse(MStr *text, bool date_only, MDateTime *out) {
    return m_rt_datetime_parse_ex(text, date_only, out, NULL);
}

static MStr *m_rt_format_datetime(int64_t millis, int32_t offset_minutes, MStr *pattern) {
    MDateTimeParts parts = m_rt_datetime_local_parts(millis, offset_minutes);
    MBuf out = {0};
    if (!pattern) {
        char buffer[128];
        /* format_datetime uses Rust `{year:04}` (width includes the sign). */
        if (offset_minutes == 0) {
            int length = snprintf(buffer, sizeof buffer,
                                  "%04" PRId64 "-%02" PRId64 "-%02" PRId64 "T%02" PRId64
                                  ":%02" PRId64 ":%02" PRId64 ".%03" PRId64 "Z",
                                  parts.year, parts.month, parts.day, parts.hour, parts.minute,
                                  parts.second, parts.millisecond);
            if (length > 0) m_buf_push(&out, buffer, (size_t)length);
        } else {
            int64_t abs_offset = offset_minutes < 0 ? -(int64_t)offset_minutes
                                                    : (int64_t)offset_minutes;
            int length = snprintf(buffer, sizeof buffer,
                                  "%04" PRId64 "-%02" PRId64 "-%02" PRId64 "T%02" PRId64
                                  ":%02" PRId64 ":%02" PRId64 ".%03" PRId64 "%c%02" PRId64
                                  ":%02" PRId64,
                                  parts.year, parts.month, parts.day, parts.hour, parts.minute,
                                  parts.second, parts.millisecond, offset_minutes < 0 ? '-' : '+',
                                  abs_offset / 60, abs_offset % 60);
            if (length > 0) m_buf_push(&out, buffer, (size_t)length);
        }
        return m_buf_text(&out);
    }
    size_t index = 0;
    while (index < pattern->len) {
        char ch = pattern->data[index++];
        if (ch != '%') {
            m_buf_push(&out, &ch, 1);
            continue;
        }
        if (index >= pattern->len) {
            m_buf_push(&out, "%", 1);
            break;
        }
        char spec = pattern->data[index++];
        char buffer[64];
        int length = 0;
        switch (spec) {
            case 'Y':
                length = snprintf(buffer, sizeof buffer, "%04" PRId64, parts.year);
                break;
            case 'm':
                length = snprintf(buffer, sizeof buffer, "%02" PRId64, parts.month);
                break;
            case 'd':
                length = snprintf(buffer, sizeof buffer, "%02" PRId64, parts.day);
                break;
            case 'H':
                length = snprintf(buffer, sizeof buffer, "%02" PRId64, parts.hour);
                break;
            case 'M':
                length = snprintf(buffer, sizeof buffer, "%02" PRId64, parts.minute);
                break;
            case 'S':
                length = snprintf(buffer, sizeof buffer, "%02" PRId64, parts.second);
                break;
            case 'f':
                length = snprintf(buffer, sizeof buffer, "%03" PRId64, parts.millisecond);
                break;
            case 'z': {
                int64_t abs_offset = offset_minutes < 0 ? -(int64_t)offset_minutes
                                                        : (int64_t)offset_minutes;
                length = snprintf(buffer, sizeof buffer, "%c%02" PRId64 ":%02" PRId64,
                                  offset_minutes < 0 ? '-' : '+', abs_offset / 60,
                                  abs_offset % 60);
                break;
            }
            case '%':
                buffer[0] = '%';
                length = 1;
                break;
            default:
                buffer[0] = '%';
                buffer[1] = spec;
                length = 2;
                break;
        }
        if (length > 0) m_buf_push(&out, buffer, (size_t)length);
    }
    return m_buf_text(&out);
}

static MStr *m_rt_datetime_format_iso(MDateTime dt) {
    return m_rt_format_datetime(dt.millis, dt.offset_minutes, NULL);
}

static MStr *m_rt_datetime_format(MDateTime dt, MStr *pattern) {
    return m_rt_format_datetime(dt.millis, dt.offset_minutes, pattern);
}

static bool m_rt_datetime_part_opt(MDateTime dt, const char *which, int64_t *out) {
    if (!which) return false;
    MDateTimeParts parts = m_rt_datetime_local_parts(dt.millis, dt.offset_minutes);
    if (strcmp(which, "epochMillis") == 0) {
        *out = dt.millis;
    } else if (strcmp(which, "epochSeconds") == 0) {
        *out = m_rt_floor_div(dt.millis, 1000);
    } else if (strcmp(which, "year") == 0) {
        *out = parts.year;
    } else if (strcmp(which, "month") == 0) {
        *out = parts.month;
    } else if (strcmp(which, "day") == 0) {
        *out = parts.day;
    } else if (strcmp(which, "hour") == 0) {
        *out = parts.hour;
    } else if (strcmp(which, "minute") == 0) {
        *out = parts.minute;
    } else if (strcmp(which, "second") == 0) {
        *out = parts.second;
    } else if (strcmp(which, "millisecond") == 0) {
        *out = parts.millisecond;
    } else if (strcmp(which, "weekday") == 0) {
        *out = parts.weekday;
    } else if (strcmp(which, "dayOfYear") == 0) {
        *out = m_rt_datetime_day_of_year(dt.millis, dt.offset_minutes);
    } else if (strcmp(which, "zoneOffsetMinutes") == 0) {
        *out = (int64_t)dt.offset_minutes;
    } else {
        return false;
    }
    return true;
}

static int64_t m_rt_datetime_part(MDateTime dt, const char *which) {
    int64_t value = 0;
    if (!m_rt_datetime_part_opt(dt, which, &value)) return 0;
    return value;
}

static MDateTime m_rt_datetime_add(MDateTime dt, int64_t nanos) {
    int64_t delta = nanos / M_RT_NANOS_PER_MILLI; /* truncates toward zero */
    dt.millis = m_rt_sat_add(dt.millis, delta);
    return dt;
}

static MDateTime m_rt_datetime_subtract(MDateTime dt, int64_t nanos) {
    int64_t delta = nanos / M_RT_NANOS_PER_MILLI;
    dt.millis = m_rt_sat_sub(dt.millis, delta);
    return dt;
}

static int64_t m_rt_datetime_difference_nanos(MDateTime a, MDateTime b) {
    return m_rt_sat_mul(m_rt_sat_sub(a.millis, b.millis), M_RT_NANOS_PER_MILLI);
}

static bool m_rt_datetime_before(MDateTime a, MDateTime b) {
    return a.millis < b.millis;
}

static bool m_rt_datetime_after(MDateTime a, MDateTime b) {
    return a.millis > b.millis;
}

static bool m_rt_datetime_eq(MDateTime a, MDateTime b) {
    return a.millis == b.millis;
}

static int m_rt_datetime_compare(MDateTime a, MDateTime b) {
    return a.millis < b.millis ? -1 : (a.millis > b.millis ? 1 : 0);
}

/* ------------------------------------------------------------------ */
/* Duration (nanoseconds)                                              */
/* ------------------------------------------------------------------ */

static int64_t m_rt_dur_zero(void) {
    return 0;
}

static int64_t m_rt_dur_from_nanos(int64_t nanos) {
    return nanos;
}

static int64_t m_rt_dur_from_millis(int64_t millis) {
    return m_rt_sat_mul(millis, M_RT_NANOS_PER_MILLI);
}

static int64_t m_rt_dur_from_seconds(int64_t seconds) {
    return m_rt_sat_mul(seconds, M_RT_NANOS_PER_SECOND);
}

static int64_t m_rt_dur_from_minutes(int64_t minutes) {
    return m_rt_dur_from_seconds(m_rt_sat_mul(minutes, 60));
}

static int64_t m_rt_dur_from_hours(int64_t hours) {
    return m_rt_dur_from_seconds(m_rt_sat_mul(hours, 3600));
}

static MStr *m_rt_dur_to_text(int64_t nanos) {
    char buffer[64];
    if (nanos % M_RT_NANOS_PER_MILLI == 0) {
        snprintf(buffer, sizeof buffer, "%" PRId64 "ms", nanos / M_RT_NANOS_PER_MILLI);
    } else {
        snprintf(buffer, sizeof buffer, "%" PRId64 "ns", nanos);
    }
    return m_text(buffer);
}

static int64_t m_rt_dur_as_nanos(int64_t nanos) {
    return nanos;
}

static int64_t m_rt_dur_to_nanos(int64_t nanos) {
    return nanos;
}

static int64_t m_rt_dur_as_millis(int64_t nanos) {
    return nanos / M_RT_NANOS_PER_MILLI;
}

static int64_t m_rt_dur_to_millis(int64_t nanos) {
    return nanos / M_RT_NANOS_PER_MILLI;
}

static int64_t m_rt_dur_as_seconds(int64_t nanos) {
    return nanos / M_RT_NANOS_PER_SECOND;
}

static int64_t m_rt_dur_to_seconds(int64_t nanos) {
    return nanos / M_RT_NANOS_PER_SECOND;
}

static int64_t m_rt_dur_as_minutes(int64_t nanos) {
    return nanos / INT64_C(60000000000);
}

static int64_t m_rt_dur_as_hours(int64_t nanos) {
    return nanos / INT64_C(3600000000000);
}

static int64_t m_rt_dur_as_days(int64_t nanos) {
    return nanos / INT64_C(86400000000000);
}

static double m_rt_dur_as_float_seconds(int64_t nanos) {
    return (double)nanos / 1000000000.0;
}

static bool m_rt_dur_is_zero(int64_t nanos) {
    return nanos == 0;
}

static bool m_rt_dur_is_negative(int64_t nanos) {
    return nanos < 0;
}

static int64_t m_rt_dur_abs(int64_t nanos) {
    return m_rt_sat_abs(nanos);
}

static int64_t m_rt_dur_negate(int64_t nanos) {
    return m_rt_sat_neg(nanos);
}

static int64_t m_rt_dur_plus(int64_t left, int64_t right) {
    return m_rt_sat_add(left, right);
}

static int64_t m_rt_dur_minus(int64_t left, int64_t right) {
    return m_rt_sat_sub(left, right);
}

static int64_t m_rt_dur_multiplied_by(int64_t nanos, double factor) {
    return m_rt_f64_to_i64_sat((double)nanos * factor);
}

static bool m_rt_dur_eq(int64_t left, int64_t right) {
    return left == right;
}

static int m_rt_dur_compare(int64_t left, int64_t right) {
    return left < right ? -1 : (left > right ? 1 : 0);
}

/* ------------------------------------------------------------------ */
/* std.sys, Clock and Env host helpers                                 */
/* ------------------------------------------------------------------ */

static int64_t m_rt_host_now_millis(void) {
    struct timespec ts;
    if (timespec_get(&ts, TIME_UTC) == 0) return 0;
    if (ts.tv_sec < 0) return 0;
    int64_t seconds = (int64_t)ts.tv_sec;
    int64_t millis;
    if (!m_rt_mul_checked(seconds, 1000, &millis)) return INT64_MAX;
    return m_rt_sat_add(millis, (int64_t)(ts.tv_nsec / 1000000));
}

static int64_t m_rt_host_now_nanos(void) {
    return m_rt_sat_mul(m_rt_host_now_millis(), M_RT_NANOS_PER_MILLI);
}

static bool m_rt_host_monotonic_origin_ready = false;
static int64_t m_rt_host_monotonic_origin = 0;
#ifdef _WIN32
static LARGE_INTEGER m_rt_host_qpc_frequency;
static LARGE_INTEGER m_rt_host_qpc_origin;
#endif

static int64_t m_rt_host_monotonic_raw_nanos(void) {
#ifdef _WIN32
    if (m_rt_host_qpc_frequency.QuadPart == 0) {
        QueryPerformanceFrequency(&m_rt_host_qpc_frequency);
    }
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    if (m_rt_host_qpc_frequency.QuadPart <= 0) return 0;
    double seconds = (double)now.QuadPart / (double)m_rt_host_qpc_frequency.QuadPart;
    return (int64_t)(seconds * 1000000000.0);
#else
    struct timespec ts;
    if (clock_gettime(M_RT_CLOCK_MONOTONIC_ID, &ts) != 0) return 0;
    int64_t seconds = (int64_t)ts.tv_sec;
    if (seconds > INT64_MAX / 1000000000) return INT64_MAX;
    return seconds * 1000000000 + (int64_t)ts.tv_nsec;
#endif
}

/* host_sys::monotonic_millis measures elapsed time from the first call. */
static int64_t m_rt_host_monotonic_millis(void) {
    int64_t now = m_rt_host_monotonic_raw_nanos();
    if (!m_rt_host_monotonic_origin_ready) {
        m_rt_host_monotonic_origin = now;
        m_rt_host_monotonic_origin_ready = true;
    }
    int64_t elapsed = now - m_rt_host_monotonic_origin;
    if (elapsed < 0) elapsed = 0;
    return elapsed / M_RT_NANOS_PER_MILLI;
}

static void m_rt_host_sleep_millis(int64_t millis) {
    if (millis <= 0) return;
#ifdef _WIN32
    int64_t remaining = millis;
    while (remaining > 0) {
        DWORD chunk = remaining > 0x7fffffffLL ? 0x7fffffffUL : (DWORD)remaining;
        Sleep(chunk);
        remaining -= (int64_t)chunk;
    }
#else
    struct timespec request;
    request.tv_sec = (time_t)(millis / 1000);
    request.tv_nsec = (long)((millis % 1000) * 1000000);
    struct timespec remaining = request;
    while (nanosleep(&remaining, &remaining) != 0 && errno == EINTR) {
    }
#endif
}

static MStr *m_rt_host_os_name(void) {
#if defined(_WIN32)
    return m_text("windows");
#elif defined(__APPLE__)
    return m_text("macos");
#elif defined(__linux__)
    return m_text("linux");
#elif defined(__ANDROID__)
    return m_text("android");
#elif defined(__FreeBSD__)
    return m_text("freebsd");
#elif defined(__OpenBSD__)
    return m_text("openbsd");
#elif defined(__NetBSD__)
    return m_text("netbsd");
#else
    return m_text("unknown");
#endif
}

static MStr *m_rt_host_arch(void) {
#if defined(__x86_64__) || defined(_M_X64)
    return m_text("x86_64");
#elif defined(__aarch64__) || defined(_M_ARM64)
    return m_text("aarch64");
#elif defined(__i386__) || defined(_M_IX86)
    return m_text("x86");
#elif defined(__arm__) || defined(_M_ARM)
    return m_text("arm");
#elif defined(__riscv) && (__riscv_xlen == 64)
    return m_text("riscv64");
#elif defined(__riscv)
    return m_text("riscv32");
#elif defined(__powerpc64__)
    return m_text("powerpc64");
#elif defined(__s390x__)
    return m_text("s390x");
#else
    return m_text("unknown");
#endif
}

static MStr *m_rt_host_family(void) {
#if defined(_WIN32)
    return m_text("windows");
#else
    return m_text("unix");
#endif
}

static MStr *m_rt_host_path_separator(void) {
#if defined(_WIN32)
    return m_text("\\");
#else
    return m_text("/");
#endif
}

static MStr *m_rt_host_line_separator(void) {
#if defined(_WIN32)
    return m_text("\r\n");
#else
    return m_text("\n");
#endif
}

static int64_t m_rt_host_cpu_count(void) {
#ifdef _WIN32
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    DWORD count = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    if (count == 0) count = info.dwNumberOfProcessors;
    return count > 0 ? (int64_t)count : 1;
#else
    long count = 0;
#if M_RT_SC_NPROCESSORS_ONLN > 0
    count = sysconf(M_RT_SC_NPROCESSORS_ONLN);
#endif
    if (count < 1) {
        /* Fall back to counting processor entries in /proc/cpuinfo. */
        FILE *file = fopen("/proc/cpuinfo", "r");
        if (file) {
            char line[256];
            long found = 0;
            while (fgets(line, sizeof line, file)) {
                if (strncmp(line, "processor", 9) == 0) found++;
            }
            fclose(file);
            count = found;
        }
    }
    return count > 0 ? (int64_t)count : 1;
#endif
}

static MStr *m_rt_host_temp_dir(void) {
    const char *value = getenv("TMPDIR");
    if (!value || !*value) value = getenv("TMP");
    if (!value || !*value) value = getenv("TEMP");
#if defined(_WIN32)
    if (!value || !*value) value = getenv("USERPROFILE");
    if (!value || !*value) value = ".";
#else
    if (!value || !*value) value = "/tmp";
#endif
    return m_text(value);
}

static int64_t m_rt_host_process_id(void) {
#ifdef _WIN32
    return (int64_t)_getpid();
#else
    return (int64_t)getpid();
#endif
}

static bool m_rt_str_has_nul(MStr *text) {
    for (size_t index = 0; index < text->len; index++) {
        if (text->data[index] == '\0') return true;
    }
    return false;
}

/* host_sys::env_get. Sets *present; returns NULL when missing. */
static MStr *m_rt_host_env_get(MStr *key, bool *present) {
    if (present) *present = false;
    if (m_rt_str_has_nul(key) || key->len == 0) return NULL;
    const char *value = getenv(key->data);
    if (!value) return NULL;
    if (present) *present = true;
    return m_text_n(value, strlen(value));
}

static bool m_rt_host_env_contains(MStr *key) {
    bool present = false;
    MStr *value = m_rt_host_env_get(key, &present);
    (void)value;
    return present;
}

static bool m_rt_host_env_set(MStr *key, MStr *value) {
    if (m_rt_str_has_nul(key) || m_rt_str_has_nul(value)) return false;
    if (key->len == 0 || memchr(key->data, '=', key->len)) return false;
#ifdef _WIN32
    return _putenv_s(key->data, value->data) == 0;
#else
    return setenv(key->data, value->data, 1) == 0;
#endif
}

static bool m_rt_host_env_remove(MStr *key) {
    if (m_rt_str_has_nul(key) || key->len == 0 || memchr(key->data, '=', key->len)) return false;
#ifdef _WIN32
    return _putenv_s(key->data, "") == 0;
#else
    return unsetenv(key->data) == 0;
#endif
}

#if defined(_WIN32)
extern char **_environ;
#define M_RT_ENVIRON _environ
#elif defined(__APPLE__)
extern char ***_NSGetEnviron(void);
#define M_RT_ENVIRON (*_NSGetEnviron())
#else
extern char **environ;
#define M_RT_ENVIRON environ
#endif

static int m_rt_env_entry_compare(const void *left, const void *right) {
    const char *a = *(const char *const *)left;
    const char *b = *(const char *const *)right;
    size_t ia = 0;
    size_t ib = 0;
    while (a[ia] && a[ia] != '=' && b[ib] && b[ib] != '=') {
        unsigned char ca = (unsigned char)a[ia];
        unsigned char cb = (unsigned char)b[ib];
        if (ca != cb) return ca < cb ? -1 : 1;
        ia++;
        ib++;
    }
    bool end_a = !a[ia] || a[ia] == '=';
    bool end_b = !b[ib] || b[ib] == '=';
    if (end_a != end_b) return end_a ? -1 : 1;
    if (end_a && end_b) {
        const char *va = a[ia] == '=' ? a + ia + 1 : "";
        const char *vb = b[ib] == '=' ? b + ib + 1 : "";
        int order = strcmp(va, vb);
        return order;
    }
    return 0;
}

/* Collect sorted KEY=VALUE environment entries. Caller frees *out_entries with
 * free() and must not free the strings inside (they belong to environ). */
static size_t m_rt_host_collect_env(char ***out_entries) {
    char **source = M_RT_ENVIRON;
    size_t count = 0;
    if (source) {
        while (source[count]) count++;
    }
    char **entries = NULL;
    if (count) {
        entries = (char **)malloc(count * sizeof(char *));
        if (!entries) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        for (size_t index = 0; index < count; index++) entries[index] = source[index];
        qsort(entries, count, sizeof(char *), m_rt_env_entry_compare);
    }
    *out_entries = entries;
    return count;
}

/* Sorted environment keys, matching std::env::vars().map(|(k, _)| k). */
static MStrList m_rt_host_env_keys(void) {
    char **entries = NULL;
    size_t count = m_rt_host_collect_env(&entries);
    MStrList keys;
    memset(&keys, 0, sizeof keys);
    for (size_t index = 0; index < count; index++) {
        const char *entry = entries[index];
        const char *equals = strchr(entry, '=');
        size_t length = equals ? (size_t)(equals - entry) : strlen(entry);
        if (length == 0) continue;
        m_text_list_push_native(&keys, m_text_n(entry, length));
    }
    free(entries);
    return keys;
}

/* Sorted KEY=VALUE environment entries as parallel key and value lists. */
static void m_rt_host_env_entries(MStrList *out_keys, MStrList *out_values) {
    char **entries = NULL;
    size_t count = m_rt_host_collect_env(&entries);
    memset(out_keys, 0, sizeof *out_keys);
    memset(out_values, 0, sizeof *out_values);
    for (size_t index = 0; index < count; index++) {
        const char *entry = entries[index];
        const char *equals = strchr(entry, '=');
        size_t key_length = equals ? (size_t)(equals - entry) : strlen(entry);
        if (key_length == 0) continue;
        const char *value = equals ? equals + 1 : "";
        m_text_list_push_native(out_keys, m_text_n(entry, key_length));
        m_text_list_push_native(out_values, m_text_n(value, strlen(value)));
    }
    free(entries);
}

static MStr *m_rt_host_home_dir(bool *present) {
    if (present) *present = false;
    const char *value = getenv("HOME");
    if (!value || !*value) value = getenv("USERPROFILE");
    if (!value || !*value) return NULL;
    if (present) *present = true;
    return m_text(value);
}

static MStr *m_rt_host_current_dir(bool *ok) {
    if (ok) *ok = false;
    size_t size = 256;
    for (int attempt = 0; attempt < 16; attempt++) {
        char *buffer = (char *)malloc(size);
        if (!buffer) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
#ifdef _WIN32
        char *result = _getcwd(buffer, (int)size);
#else
        char *result = getcwd(buffer, size);
#endif
        if (result) {
            MStr *text = m_text_n(result, strlen(result));
            free(buffer);
            if (ok) *ok = true;
            return text;
        }
        int saved = errno;
        free(buffer);
        if (saved != ERANGE) return NULL;
        if (size > (SIZE_MAX / 2)) return NULL;
        size *= 2;
    }
    return NULL;
}

static bool m_rt_host_set_current_dir(MStr *path) {
    if (m_rt_str_has_nul(path) || path->len == 0) return false;
#ifdef _WIN32
    return _chdir(path->data) == 0;
#else
    return chdir(path->data) == 0;
#endif
}

static MStr *m_rt_host_exe_path(bool *present) {
    if (present) *present = false;
#if defined(_WIN32)
    char buffer[4096];
    DWORD length = GetModuleFileNameA(NULL, buffer, (DWORD)sizeof buffer);
    if (length == 0 || length >= sizeof buffer) return NULL;
    if (present) *present = true;
    return m_text_n(buffer, length);
#elif defined(__APPLE__)
    uint32_t size = 0;
    _NSGetExecutablePath(NULL, &size);
    if (size == 0) return NULL;
    char *buffer = (char *)malloc(size);
    if (!buffer) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    if (_NSGetExecutablePath(buffer, &size) != 0) {
        free(buffer);
        return NULL;
    }
    MStr *text = m_text_n(buffer, strlen(buffer));
    free(buffer);
    if (present) *present = true;
    return text;
#elif defined(__linux__)
    size_t size = 256;
    for (int attempt = 0; attempt < 16; attempt++) {
        char *buffer = (char *)malloc(size + 1);
        if (!buffer) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        ssize_t length = readlink("/proc/self/exe", buffer, size);
        if (length >= 0 && (size_t)length < size) {
            MStr *text = m_text_n(buffer, (size_t)length);
            free(buffer);
            if (present) *present = true;
            return text;
        }
        free(buffer);
        if (size > (SIZE_MAX / 2)) return NULL;
        size *= 2;
    }
    return NULL;
#else
    return NULL;
#endif
}
