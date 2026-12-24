/* Morrow native runtime (generated) */
#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <direct.h>
#include <io.h>
#include <process.h>
#else
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>
#endif

typedef struct MStr {
    char *data;
    size_t len;
} MStr;

static MStr *m_text_n(const char *data, size_t len) {
    MStr *text = (MStr *)malloc(sizeof(MStr));
    if (!text) { fputs("morrow: out of memory\n", stderr); exit(1); }
    text->data = (char *)malloc(len + 1);
    if (!text->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
    if (len) memcpy(text->data, data, len);
    text->data[len] = '\0';
    text->len = len;
    return text;
}

static MStr *m_text(const char *literal) {
    return m_text_n(literal, strlen(literal));
}

static MStr *m_ffi_text(const char *text) {
    if (!text) return m_text("");
    return m_text_n(text, strlen(text));
}

typedef struct MClosure {
    void (*invoke)(void);
    void *env;
} MClosure;

typedef struct MStrList {
    size_t len;
    MStr **items;
    /* Original C array when this value came from C; NULL for a Morrow list. */
    char **native;
} MStrList;

typedef struct MIntList {
    size_t len;
    int64_t *items;
} MIntList;

static void m_panic(MStr *message);

static MStrList m_text_list(size_t len, MStr **items) {
    MStrList list;
    list.len = len;
    list.native = NULL;
    list.items = NULL;
    if (len) {
        list.items = (MStr **)malloc(len * sizeof(MStr *));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        memcpy(list.items, items, len * sizeof(MStr *));
    }
    return list;
}

static MStrList m_ffi_text_list(char **native, size_t len) {
    MStrList list;
    list.len = len;
    list.native = native;
    list.items = NULL;
    if (len) {
        list.items = (MStr **)malloc(len * sizeof(MStr *));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < len; i++) {
            list.items[i] = m_ffi_text(native ? native[i] : NULL);
        }
    }
    return list;
}

static MStrList m_ffi_text_list_scan(char **native) {
    size_t len = 0;
    if (native) {
        while (native[len]) len++;
    }
    return m_ffi_text_list(native, len);
}

static char **m_ffi_text_list_to_c(MStrList list) {
    if (list.native) return list.native;
    if (!list.len) return NULL;
    char **out = (char **)malloc(list.len * sizeof(char *));
    if (!out) { fputs("morrow: out of memory\n", stderr); exit(1); }
    for (size_t i = 0; i < list.len; i++) {
        out[i] = list.items[i] ? list.items[i]->data : NULL;
    }
    return out;
}

static void m_ffi_text_list_free(char **out, MStrList list) {
    if (out && out != list.native) free(out);
}

static MIntList m_int_list(size_t len, int64_t *items) {
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        memcpy(list.items, items, len * sizeof(int64_t));
    }
    return list;
}

static MIntList m_ffi_int_list_scan(int *native) {
    size_t len = 0;
    if (native) {
        while (native[len]) len++;
    }
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < len; i++) list.items[i] = (int64_t)native[i];
    }
    return list;
}

static int *m_ffi_int_list_to_c(MIntList list) {
    if (!list.len) return NULL;
    int *out = (int *)malloc(list.len * sizeof(int));
    if (!out) { fputs("morrow: out of memory\n", stderr); exit(1); }
    for (size_t i = 0; i < list.len; i++) out[i] = (int)list.items[i];
    return out;
}

static void m_ffi_int_list_sync_free(int *out, MIntList list) {
    if (!out) return;
    for (size_t i = 0; i < list.len; i++) list.items[i] = (int64_t)out[i];
    free(out);
}

static MStr *m_text_list_get(MStrList list, int64_t index) {
    if (index < 0 || (size_t)index >= list.len) m_panic(m_text("list index out of bounds"));
    return list.items[index];
}

static int64_t m_int_list_get(MIntList list, int64_t index) {
    if (index < 0 || (size_t)index >= list.len) m_panic(m_text("list index out of bounds"));
    return list.items[index];
}

static MStr *m_concat(MStr *left, MStr *right) {
    MStr *text = (MStr *)malloc(sizeof(MStr));
    if (!text) { fputs("morrow: out of memory\n", stderr); exit(1); }
    text->len = left->len + right->len;
    text->data = (char *)malloc(text->len + 1);
    if (!text->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
    if (left->len) memcpy(text->data, left->data, left->len);
    if (right->len) memcpy(text->data + left->len, right->data, right->len);
    text->data[text->len] = '\0';
    return text;
}

static bool m_text_eq(MStr *left, MStr *right) {
    return left->len == right->len && (left->len == 0 || memcmp(left->data, right->data, left->len) == 0);
}

static bool m_text_lt(MStr *left, MStr *right) {
    size_t shared = left->len < right->len ? left->len : right->len;
    int order = shared ? memcmp(left->data, right->data, shared) : 0;
    if (order != 0) return order < 0;
    return left->len < right->len;
}

static void m_panic(MStr *message);

static int64_t m_add_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_add_overflow(a, b, &result)) m_panic(m_text("integer overflow in `+`"));
    return result;
}

static int64_t m_sub_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_sub_overflow(a, b, &result)) m_panic(m_text("integer overflow in `-`"));
    return result;
}

static int64_t m_mul_int(int64_t a, int64_t b) {
    int64_t result;
    if (__builtin_mul_overflow(a, b, &result)) m_panic(m_text("integer overflow in `*`"));
    return result;
}

static int64_t m_div_int(int64_t a, int64_t b) {
    if (b == 0) m_panic(m_text("integer division by zero"));
    if (a == INT64_MIN && b == -1) m_panic(m_text("integer overflow in `/`"));
    return a / b;
}

static int64_t m_rem_int(int64_t a, int64_t b) {
    if (b == 0) m_panic(m_text("integer remainder by zero"));
    if (a == INT64_MIN && b == -1) m_panic(m_text("integer overflow in `%`"));
    return a % b;
}

static int64_t m_neg_int(int64_t value) {
    if (value == INT64_MIN) m_panic(m_text("integer overflow in unary `-`"));
    return -value;
}

static MStr *m_text_of_int(int64_t value) {
    char buffer[32];
    snprintf(buffer, sizeof buffer, "%" PRId64, value);
    return m_text(buffer);
}

static MStr *m_text_of_bool(bool value) {
    return m_text(value ? "true" : "false");
}

static MStr *m_text_of_float_prec(double value, int precision) {
    char buffer[512];
    if (isnan(value)) return m_text("NaN");
    if (isinf(value)) return m_text(signbit(value) ? "-inf" : "inf");
    if (precision < 0) precision = 0;
    if (precision > 100) precision = 100;
    snprintf(buffer, sizeof buffer, "%.*f", precision, value);
    return m_text(buffer);
}

/* Match Morrow's `Float` display: the shortest decimal that round-trips, never
   in exponent form, and with `.0` on whole values. C's `%g` finds the shortest
   significant digits; this expands them into plain decimal notation. */
static MStr *m_text_of_float(double value) {
    char buffer[1024];
    if (isnan(value)) return m_text("NaN");
    if (isinf(value)) return m_text(signbit(value) ? "-inf" : "inf");
    /* The interpreter prints whole floats with one fixed decimal, which is the
       exact binary value, not the shortest round-trip. */
    if (value == trunc(value)) {
        snprintf(buffer, sizeof buffer, "%.1f", value);
        return m_text(buffer);
    }
    for (int precision = 1; precision <= 17; precision++) {
        snprintf(buffer, sizeof buffer, "%.*g", precision, value);
        char *end = NULL;
        double round_trip = strtod(buffer, &end);
        if (end && *end == '\0' && round_trip == value) break;
    }
    char digits[32];
    int count = 0;
    int negative = 0;
    int exponent = 0;
    int integer_digits = 0;
    const char *cursor = buffer;
    if (*cursor == '-') { negative = 1; cursor++; }
    const char *exponent_at = strchr(cursor, 'e');
    if (!exponent_at) exponent_at = strchr(cursor, 'E');
    const char *end_of_digits = exponent_at ? exponent_at : cursor + strlen(cursor);
    const char *dot = strchr(cursor, '.');
    integer_digits = dot && dot < end_of_digits
        ? (int)(dot - cursor)
        : (int)(end_of_digits - cursor);
    for (const char *scan = cursor; scan < end_of_digits; scan++) {
        if (*scan >= '0' && *scan <= '9' && count < 31) digits[count++] = *scan;
    }
    if (exponent_at) exponent = atoi(exponent_at + 1);
    int point = integer_digits + exponent;
    char out[1024];
    int length = 0;
    if (negative) out[length++] = '-';
    if (point <= 0) {
        out[length++] = '0';
        out[length++] = '.';
        for (int i = 0; i < -point; i++) out[length++] = '0';
        for (int i = 0; i < count; i++) out[length++] = digits[i];
    } else if (point >= count) {
        for (int i = 0; i < count; i++) out[length++] = digits[i];
        for (int i = count; i < point; i++) out[length++] = '0';
        out[length++] = '.';
        out[length++] = '0';
    } else {
        for (int i = 0; i < point; i++) out[length++] = digits[i];
        out[length++] = '.';
        for (int i = point; i < count; i++) out[length++] = digits[i];
    }
    out[length] = '\0';
    return m_text_n(out, (size_t)length);
}

typedef struct MNum {
    bool is_float;
    int64_t i;
    double f;
} MNum;

static MNum m_num_int(int64_t value) {
    MNum result;
    result.is_float = false;
    result.i = value;
    result.f = (double)value;
    return result;
}

static MNum m_num_float(double value) {
    MNum result;
    result.is_float = true;
    result.i = 0;
    result.f = value;
    return result;
}

static double m_num_as_float(MNum value) {
    return value.is_float ? value.f : (double)value.i;
}

static int64_t m_num_to_int(MNum value) {
    return value.is_float ? (int64_t)value.f : value.i;
}

static double m_num_to_float(MNum value) {
    return m_num_as_float(value);
}

static MNum m_num_add(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) + m_num_as_float(b));
    return m_num_int(m_add_int(a.i, b.i));
}

static MNum m_num_sub(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) - m_num_as_float(b));
    return m_num_int(m_sub_int(a.i, b.i));
}

static MNum m_num_mul(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) * m_num_as_float(b));
    return m_num_int(m_mul_int(a.i, b.i));
}

static MNum m_num_div(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(m_num_as_float(a) / m_num_as_float(b));
    return m_num_int(m_div_int(a.i, b.i));
}

static MNum m_num_rem(MNum a, MNum b) {
    if (a.is_float || b.is_float) return m_num_float(fmod(m_num_as_float(a), m_num_as_float(b)));
    return m_num_int(m_rem_int(a.i, b.i));
}

static MNum m_num_neg(MNum a) {
    if (a.is_float) return m_num_float(-a.f);
    return m_num_int(m_neg_int(a.i));
}

static int m_num_cmp(MNum a, MNum b) {
    if (!a.is_float && !b.is_float) return a.i < b.i ? -1 : (a.i > b.i ? 1 : 0);
    double x = m_num_as_float(a);
    double y = m_num_as_float(b);
    return x < y ? -1 : (x > y ? 1 : 0);
}

static bool m_num_eq(MNum a, MNum b) {
    if (!a.is_float && !b.is_float) return a.i == b.i;
    return m_num_as_float(a) == m_num_as_float(b);
}

static MStr *m_text_of_num(MNum value) {
    return value.is_float ? m_text_of_float(value.f) : m_text_of_int(value.i);
}

static void m_print_text(MStr *text);
static void m_eprint_text(MStr *text);

static void m_print_num(MNum value) {
    m_print_text(m_text_of_num(value));
}

static void m_eprint_num(MNum value) {
    m_eprint_text(m_text_of_num(value));
}

static void m_print_text(MStr *text) {
    if (text->len) fwrite(text->data, 1, text->len, stdout);
    fputc('\n', stdout);
}

static void m_print_int(int64_t value) {
    printf("%" PRId64 "\n", value);
}

static void m_print_bool(bool value) {
    fputs(value ? "true\n" : "false\n", stdout);
}

static void m_print_float(double value) {
    m_print_text(m_text_of_float(value));
}

static void m_eprint_text(MStr *text) {
    if (text->len) fwrite(text->data, 1, text->len, stderr);
    fputc('\n', stderr);
}

static void m_eprint_int(int64_t value) {
    fprintf(stderr, "%" PRId64 "\n", value);
}

static void m_eprint_bool(bool value) {
    fputs(value ? "true\n" : "false\n", stderr);
}

static void m_eprint_float(double value) {
    m_eprint_text(m_text_of_float(value));
}

static void m_panic(MStr *message) {
    fflush(stdout);
    fprintf(stderr, "panic: %s\n", message->data);
    exit(101);
}

static void m_assert(bool condition, MStr *message) {
    if (!condition) m_panic(message);
}

/* std.math helpers: mirrored by crates/morrow-interpreter/src/host_math.rs. */
static uint64_t m_math_rng_state = 0;
static bool m_math_rng_ready = false;
static uint64_t m_math_mix64(uint64_t value) {
    value = (value ^ (value >> 30)) * 0xBF58476D1CE4E5B9ULL;
    value = (value ^ (value >> 27)) * 0x94D049BB133111EBULL;
    return value ^ (value >> 31);
}
static uint64_t m_math_fresh_seed(void) {
    struct timespec ts;
    if (timespec_get(&ts, TIME_UTC) == 0) {
        ts.tv_sec = time(NULL);
        ts.tv_nsec = 0;
    }
    uint64_t nanos = (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
#ifdef _WIN32
    uint64_t pid = (uint64_t)_getpid();
#else
    uint64_t pid = (uint64_t)getpid();
#endif
    uint8_t marker = 0;
    return m_math_mix64(nanos ^ (pid * 0x9E3779B97F4A7C15ULL) ^ (uint64_t)(uintptr_t)&marker);
}
static uint64_t m_math_hash1(int64_t index) {
    return m_math_mix64(((uint64_t)index * 0x9E3779B97F4A7C15ULL) ^ 0x6A09E667F3BCC908ULL);
}
static uint64_t m_math_hash2(int64_t x, int64_t y) {
    return m_math_mix64(((uint64_t)x * 0x9E3779B97F4A7C15ULL) ^ ((uint64_t)y * 0xC2B2AE3D27D4EB4FULL) ^ 0x6A09E667F3BCC908ULL);
}
static double m_math_hash_unit(uint64_t hash) {
    return (double)(hash >> 11) * (1.0 / 9007199254740992.0);
}
static double m_math_fade(double t) { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
static double m_math_lerp(double a, double b, double t) { return a + (b - a) * t; }
static double m_math_inverse_lerp(double a, double b, double value) {
    double range = b - a;
    return range == 0.0 ? 0.0 : (value - a) / range;
}
static double m_math_clamp(double value, double min, double max) {
    return value < min ? min : (value > max ? max : value);
}
static double m_math_sign(double x) {
    return x > 0.0 ? 1.0 : (x < 0.0 ? -1.0 : x);
}
static double m_math_smoothstep(double edge0, double edge1, double x) {
    double t = m_math_clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
static double m_math_remap(double value, double in_min, double in_max, double out_min, double out_max) {
    return m_math_lerp(out_min, out_max, m_math_inverse_lerp(in_min, in_max, value));
}
static double m_math_noise(double x) {
    double base = floor(x);
    int64_t ix = (int64_t)base;
    double fx = x - base;
    double a = m_math_hash_unit(m_math_hash1(ix));
    double b = m_math_hash_unit(m_math_hash1(ix + 1));
    return m_math_lerp(a, b, m_math_fade(fx));
}
static double m_math_noise2(double x, double y) {
    double bx = floor(x);
    double by = floor(y);
    int64_t ix = (int64_t)bx;
    int64_t iy = (int64_t)by;
    double fx = x - bx;
    double fy = y - by;
    double a = m_math_hash_unit(m_math_hash2(ix, iy));
    double b = m_math_hash_unit(m_math_hash2(ix + 1, iy));
    double c = m_math_hash_unit(m_math_hash2(ix, iy + 1));
    double d = m_math_hash_unit(m_math_hash2(ix + 1, iy + 1));
    return m_math_lerp(m_math_lerp(a, b, m_math_fade(fx)), m_math_lerp(c, d, m_math_fade(fx)), m_math_fade(fy));
}
static double m_math_perlin(double x) {
    double base = floor(x);
    int64_t ix = (int64_t)base;
    double fx = x - base;
    double g0 = (m_math_hash1(ix) & 1) == 0 ? 1.0 : -1.0;
    double g1 = (m_math_hash1(ix + 1) & 1) == 0 ? 1.0 : -1.0;
    double a = g0 * fx;
    double b = g1 * (fx - 1.0);
    return m_math_lerp(a, b, m_math_fade(fx));
}
static void m_math_gradient(uint64_t index, double *gx, double *gy) {
    const double s = 0.7071067811865476;
    switch (index & 7) {
        case 0: *gx = 1.0; *gy = 0.0; break;
        case 1: *gx = s; *gy = s; break;
        case 2: *gx = 0.0; *gy = 1.0; break;
        case 3: *gx = -s; *gy = s; break;
        case 4: *gx = -1.0; *gy = 0.0; break;
        case 5: *gx = -s; *gy = -s; break;
        case 6: *gx = 0.0; *gy = -1.0; break;
        default: *gx = s; *gy = -s; break;
    }
}
static double m_math_perlin2(double x, double y) {
    double bx = floor(x);
    double by = floor(y);
    int64_t ix = (int64_t)bx;
    int64_t iy = (int64_t)by;
    double fx = x - bx;
    double fy = y - by;
    double gx00, gy00, gx10, gy10, gx01, gy01, gx11, gy11;
    m_math_gradient(m_math_hash2(ix, iy), &gx00, &gy00);
    m_math_gradient(m_math_hash2(ix + 1, iy), &gx10, &gy10);
    m_math_gradient(m_math_hash2(ix, iy + 1), &gx01, &gy01);
    m_math_gradient(m_math_hash2(ix + 1, iy + 1), &gx11, &gy11);
    double n00 = gx00 * fx + gy00 * fy;
    double n10 = gx10 * (fx - 1.0) + gy10 * fy;
    double n01 = gx01 * fx + gy01 * (fy - 1.0);
    double n11 = gx11 * (fx - 1.0) + gy11 * (fy - 1.0);
    double nx0 = m_math_lerp(n00, n10, m_math_fade(fx));
    double nx1 = m_math_lerp(n01, n11, m_math_fade(fx));
    return m_math_lerp(nx0, nx1, m_math_fade(fy)) * 1.4142135623730951;
}
static double m_math_fbm(double x, double y, int64_t octaves) {
    if (octaves < 1 || octaves > 16) m_panic(m_text("fbm: octaves must be between 1 and 16"));
    double total = 0.0, amplitude = 1.0, normal = 0.0, frequency = 1.0;
    for (int64_t index = 0; index < octaves; index++) {
        total += m_math_noise2(x * frequency + (double)index * 17.0, y * frequency - (double)index * 13.0) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return total / normal;
}
static double m_math_fbm1(double x, int64_t octaves) {
    if (octaves < 1 || octaves > 16) m_panic(m_text("fbm: octaves must be between 1 and 16"));
    double total = 0.0, amplitude = 1.0, normal = 0.0, frequency = 1.0;
    for (int64_t index = 0; index < octaves; index++) {
        total += m_math_noise(x * frequency + (double)index * 17.0) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return total / normal;
}
static double m_math_log(double value, double base) {
    return log(value) / log(base);
}
static double m_math_fract(double value) {
    return value - trunc(value);
}
static double m_math_wrap(double value, double min, double max) {
    if (max <= min) m_panic(m_text("std.math.wrap needs max greater than min"));
    double range = max - min;
    double wrapped = fmod(value - min, range);
    if (wrapped < 0.0) wrapped += range;
    return wrapped + min;
}
static double m_math_round_to(double value, int64_t digits) {
    if (digits < -15 || digits > 15) m_panic(m_text("std.math.roundTo needs between -15 and 15 digits"));
    double factor = pow(10.0, (double)digits);
    return round(value * factor) / factor;
}
static bool m_math_approx_equal(double a, double b, double epsilon) {
    if (epsilon < 0.0) m_panic(m_text("std.math.approxEqual needs a non-negative epsilon"));
    return fabs(a - b) <= epsilon;
}
static double m_math_move_towards(double current, double target, double max_delta) {
    if (max_delta < 0.0) m_panic(m_text("std.math.moveTowards needs a non-negative limit"));
    double delta = target - current;
    if (fabs(delta) <= max_delta) return target;
    return delta > 0.0 ? current + max_delta : current - max_delta;
}
static void m_math_seed(int64_t value) {
    m_math_rng_state = (uint64_t)value;
    m_math_rng_ready = true;
}
static uint64_t m_math_next(void) {
    if (!m_math_rng_ready) {
        m_math_rng_state = m_math_fresh_seed();
        m_math_rng_ready = true;
    }
    m_math_rng_state += 0x9E3779B97F4A7C15ULL;
    return m_math_mix64(m_math_rng_state);
}
static double m_math_random(void) {
    return (double)(m_math_next() >> 11) * (1.0 / 9007199254740992.0);
}
static double m_math_random_range(double min, double max) {
    if (min > max) m_panic(m_text("randomRange: min must not be greater than max"));
    return min + m_math_random() * (max - min);
}
static int64_t m_math_random_int(int64_t min, int64_t max) {
    if (min > max) m_panic(m_text("randomInt: min must not be greater than max"));
    uint64_t span = (uint64_t)max - (uint64_t)min + 1;
    uint64_t next = m_math_next();
    uint64_t offset = span == 0 ? next : next % span;
    return (int64_t)((uint64_t)min + offset);
}
static bool m_math_random_bool(void) { return (m_math_next() & 1) != 0; }
static double m_math_random_gaussian(void) {
    double u1 = 1.0 - m_math_random();
    double u2 = m_math_random();
    return sqrt(-2.0 * log(u1)) * cos(6.283185307179586 * u2);
}
static double m_math_random_normal(double mean, double stddev) {
    return mean + stddev * m_math_random_gaussian();
}
static int64_t m_math_abs_i(int64_t value) {
    if (value == INT64_MIN) m_panic(m_text("math.abs: result overflows Int"));
    return value < 0 ? -value : value;
}
static int64_t m_math_min_i(int64_t a, int64_t b) { return a < b ? a : b; }
static int64_t m_math_max_i(int64_t a, int64_t b) { return a > b ? a : b; }
static int64_t m_math_clamp_i(int64_t value, int64_t min, int64_t max) {
    return value < min ? min : (value > max ? max : value);
}
static int64_t m_math_gcd(int64_t a, int64_t b) {
    uint64_t x = a < 0 ? (uint64_t)(-(a + 1)) + 1 : (uint64_t)a;
    uint64_t y = b < 0 ? (uint64_t)(-(b + 1)) + 1 : (uint64_t)b;
    while (y != 0) {
        uint64_t rest = x % y;
        x = y;
        y = rest;
    }
    if (x > (uint64_t)INT64_MAX) m_panic(m_text("gcd: result overflows Int"));
    return (int64_t)x;
}
static int64_t m_math_lcm(int64_t a, int64_t b) {
    if (a == 0 || b == 0) return 0;
    uint64_t a_abs = a < 0 ? (uint64_t)(-(a + 1)) + 1 : (uint64_t)a;
    uint64_t b_abs = b < 0 ? (uint64_t)(-(b + 1)) + 1 : (uint64_t)b;
    uint64_t divisor = (uint64_t)m_math_gcd(a, b);
    unsigned __int128 result = (unsigned __int128)(a_abs / divisor) * (unsigned __int128)b_abs;
    if (result > (unsigned __int128)INT64_MAX) m_panic(m_text("lcm: result overflows Int"));
    return (int64_t)result;
}
static bool m_math_is_prime(int64_t n) {
    if (n < 2) return false;
    if (n < 4) return true;
    if (n % 2 == 0 || n % 3 == 0) return false;
    for (int64_t factor = 5; factor <= n / factor; factor += 6) {
        if (n % factor == 0 || n % (factor + 2) == 0) return false;
    }
    return true;
}
static int64_t m_math_factorial(int64_t n) {
    if (n < 0 || n > 20) m_panic(m_text("factorial: argument must be between 0 and 20"));
    int64_t result = 1;
    for (int64_t value = 2; value <= n; value++) result *= value;
    return result;
}

/* Text helpers shared by Text methods and std.text. */
typedef struct MBuf {
    char *data;
    size_t len;
    size_t cap;
} MBuf;

static void m_buf_push(MBuf *buffer, const char *data, size_t len) {
    if (buffer->len + len > buffer->cap) {
        size_t cap = buffer->cap ? buffer->cap * 2 : 16;
        while (cap < buffer->len + len) cap *= 2;
        buffer->data = (char *)realloc(buffer->data, cap);
        if (!buffer->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
        buffer->cap = cap;
    }
    if (len) memcpy(buffer->data + buffer->len, data, len);
    buffer->len += len;
}

static MStr *m_buf_text(MBuf *buffer) {
    MStr *text = m_text_n(buffer->data ? buffer->data : "", buffer->len);
    free(buffer->data);
    return text;
}

static void m_text_list_push_native(MStrList *list, MStr *item) {
    list->items = (MStr **)realloc(list->items, (list->len + 1) * sizeof(MStr *));
    if (!list->items) { fputs("morrow: out of memory\n", stderr); exit(1); }
    list->items[list->len++] = item;
    list->native = NULL;
}

static bool m_is_space(char c) {
    return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0b' || c == '\x0c';
}

static int64_t m_text_char_len(MStr *text) {
    int64_t count = 0;
    for (size_t i = 0; i < text->len; i++) {
        if (((unsigned char)text->data[i] & 0xC0) != 0x80) count++;
    }
    return count;
}

static int64_t m_utf8_chars_before(const char *data, size_t byte_index) {
    int64_t count = 0;
    for (size_t i = 0; i < byte_index; i++) {
        if (((unsigned char)data[i] & 0xC0) != 0x80) count++;
    }
    return count;
}

static bool m_text_starts_with(MStr *text, MStr *prefix) {
    return text->len >= prefix->len && (prefix->len == 0 || memcmp(text->data, prefix->data, prefix->len) == 0);
}

static bool m_text_ends_with(MStr *text, MStr *suffix) {
    return text->len >= suffix->len && (suffix->len == 0 || memcmp(text->data + text->len - suffix->len, suffix->data, suffix->len) == 0);
}

static bool m_text_contains(MStr *text, MStr *needle) {
    if (needle->len == 0) return true;
    if (needle->len > text->len) return false;
    for (size_t i = 0; i + needle->len <= text->len; i++) {
        if (memcmp(text->data + i, needle->data, needle->len) == 0) return true;
    }
    return false;
}

static MStr *m_text_trim(MStr *text) {
    size_t start = 0;
    size_t end = text->len;
    while (start < end && m_is_space(text->data[start])) start++;
    while (end > start && m_is_space(text->data[end - 1])) end--;
    return m_text_n(text->data + start, end - start);
}

static MStr *m_text_lower(MStr *text) {
    MBuf out = {0};
    m_buf_push(&out, text->data, text->len);
    for (size_t i = 0; i < out.len; i++) {
        if (out.data[i] >= 'A' && out.data[i] <= 'Z') out.data[i] = (char)(out.data[i] - 'A' + 'a');
    }
    return m_buf_text(&out);
}

static MStr *m_text_upper(MStr *text) {
    MBuf out = {0};
    m_buf_push(&out, text->data, text->len);
    for (size_t i = 0; i < out.len; i++) {
        if (out.data[i] >= 'a' && out.data[i] <= 'z') out.data[i] = (char)(out.data[i] - 'a' + 'A');
    }
    return m_buf_text(&out);
}

static MStr *m_text_replace(MStr *text, MStr *from, MStr *to) {
    MBuf out = {0};
    if (from->len == 0) {
        m_buf_push(&out, to->data, to->len);
        for (size_t i = 0; i < text->len; i++) {
            m_buf_push(&out, text->data + i, 1);
            if (i + 1 == text->len || ((unsigned char)text->data[i + 1] & 0xC0) != 0x80) {
                m_buf_push(&out, to->data, to->len);
            }
        }
        return m_buf_text(&out);
    }
    size_t i = 0;
    while (i < text->len) {
        if (i + from->len <= text->len && memcmp(text->data + i, from->data, from->len) == 0) {
            m_buf_push(&out, to->data, to->len);
            i += from->len;
        } else {
            m_buf_push(&out, text->data + i, 1);
            i++;
        }
    }
    return m_buf_text(&out);
}

static MStrList m_text_split(MStr *text, MStr *separator) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    if (separator->len == 0) {
        m_text_list_push_native(&list, m_text(""));
        for (size_t i = 0; i < text->len; ) {
            size_t start = i;
            i++;
            while (i < text->len && ((unsigned char)text->data[i] & 0xC0) == 0x80) i++;
            m_text_list_push_native(&list, m_text_n(text->data + start, i - start));
        }
        m_text_list_push_native(&list, m_text(""));
        return list;
    }
    size_t start = 0;
    size_t i = 0;
    while (i + separator->len <= text->len) {
        if (memcmp(text->data + i, separator->data, separator->len) == 0) {
            m_text_list_push_native(&list, m_text_n(text->data + start, i - start));
            i += separator->len;
            start = i;
        } else {
            i++;
        }
    }
    m_text_list_push_native(&list, m_text_n(text->data + start, text->len - start));
    return list;
}

static MStrList m_text_split_whitespace(MStr *text) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    size_t i = 0;
    while (i < text->len) {
        while (i < text->len && m_is_space(text->data[i])) i++;
        if (i >= text->len) break;
        size_t start = i;
        while (i < text->len && !m_is_space(text->data[i])) i++;
        m_text_list_push_native(&list, m_text_n(text->data + start, i - start));
    }
    return list;
}

static MStrList m_text_lines(MStr *text) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    size_t i = 0;
    while (i < text->len) {
        size_t start = i;
        while (i < text->len && text->data[i] != '\n') i++;
        size_t end = i;
        if (end > start && text->data[end - 1] == '\r') end--;
        m_text_list_push_native(&list, m_text_n(text->data + start, end - start));
        if (i < text->len && text->data[i] == '\n') i++;
    }
    return list;
}

static MIntList m_text_bytes(MStr *text) {
    MIntList list;
    list.len = text->len;
    list.items = NULL;
    if (text->len) {
        list.items = (int64_t *)malloc(text->len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < text->len; i++) list.items[i] = (int64_t)(unsigned char)text->data[i];
    }
    return list;
}

static int64_t m_text_index_of(MStr *text, MStr *needle) {
    if (needle->len == 0) return 0;
    if (needle->len > text->len) return -1;
    for (size_t i = 0; i + needle->len <= text->len; i++) {
        if (memcmp(text->data + i, needle->data, needle->len) == 0) {
            return m_utf8_chars_before(text->data, i);
        }
    }
    return -1;
}

static int64_t m_text_last_index_of(MStr *text, MStr *needle) {
    if (needle->len == 0) return m_text_char_len(text);
    if (needle->len > text->len) return -1;
    for (size_t i = text->len - needle->len + 1; i > 0; i--) {
        size_t at = i - 1;
        if (memcmp(text->data + at, needle->data, needle->len) == 0) {
            return m_utf8_chars_before(text->data, at);
        }
    }
    return -1;
}

static bool m_text_slice_chars(MStr *text, int64_t start, int64_t end, MStr **out) {
    if (start < 0 || end < start) return false;
    int64_t chars = m_text_char_len(text);
    if (end > chars) return false;
    size_t byte_start = text->len;
    size_t byte_end = text->len;
    int64_t index = 0;
    for (size_t i = 0; i <= text->len; i++) {
        if (i == text->len || ((unsigned char)text->data[i] & 0xC0) != 0x80) {
            if (index == start) byte_start = i;
            if (index == end) { byte_end = i; break; }
            index++;
        }
    }
    *out = m_text_n(text->data + byte_start, byte_end - byte_start);
    return true;
}

static MStr *m_text_quote(MStr *text) {
    MBuf out = {0};
    m_buf_push(&out, "\"", 1);
    for (size_t i = 0; i < text->len; i++) {
        unsigned char c = (unsigned char)text->data[i];
        switch (c) {
            case '"': m_buf_push(&out, "\\\"", 2); break;
            case '\\': m_buf_push(&out, "\\\\", 2); break;
            case '\n': m_buf_push(&out, "\\n", 2); break;
            case '\r': m_buf_push(&out, "\\r", 2); break;
            case '\t': m_buf_push(&out, "\\t", 2); break;
            default: m_buf_push(&out, (const char *)&c, 1); break;
        }
    }
    m_buf_push(&out, "\"", 1);
    return m_buf_text(&out);
}

static MStr *m_text_hex(MStr *text, int upper) {
    const char *digits = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    int64_t value = strtoll(text->data, NULL, 10);
    char buffer[32];
    int length = 0;
    unsigned long long u = value < 0 ? (unsigned long long)(-(value + 1)) + 1ULL : (unsigned long long)value;
    if (value < 0) buffer[length++] = '-';
    char tmp[24];
    int count = 0;
    do { tmp[count++] = digits[u % 16]; u /= 16; } while (u);
    while (count) buffer[length++] = tmp[--count];
    buffer[length] = '\0';
    return m_text_n(buffer, (size_t)length);
}

static MStr *m_text_bin(MStr *text) {
    int64_t value = strtoll(text->data, NULL, 10);
    char buffer[80];
    int length = 0;
    unsigned long long u = value < 0 ? (unsigned long long)(-(value + 1)) + 1ULL : (unsigned long long)value;
    if (value < 0) buffer[length++] = '-';
    char tmp[72];
    int count = 0;
    do { tmp[count++] = (char)('0' + (u & 1)); u >>= 1; } while (u);
    while (count) buffer[length++] = tmp[--count];
    buffer[length] = '\0';
    return m_text_n(buffer, (size_t)length);
}

static MStr *m_text_oct(MStr *text) {
    int64_t value = strtoll(text->data, NULL, 10);
    char buffer[40];
    int length = 0;
    unsigned long long u = value < 0 ? (unsigned long long)(-(value + 1)) + 1ULL : (unsigned long long)value;
    if (value < 0) buffer[length++] = '-';
    char tmp[32];
    int count = 0;
    do { tmp[count++] = (char)('0' + (u & 7)); u >>= 3; } while (u);
    while (count) buffer[length++] = tmp[--count];
    buffer[length] = '\0';
    return m_text_n(buffer, (size_t)length);
}

static MStr *m_text_pad_left(MStr *text, int64_t width) {
    int64_t count = m_text_char_len(text);
    if (count >= width) return text;
    MBuf out = {0};
    for (int64_t i = 0; i < width - count; i++) m_buf_push(&out, " ", 1);
    m_buf_push(&out, text->data, text->len);
    return m_buf_text(&out);
}

/* Range values. */
typedef struct { int64_t start; int64_t end; bool inclusive; } MRange;
static int64_t m_rt_range_len(MRange range) {
    int64_t span = range.inclusive ? (range.end - range.start) + 1 : (range.end - range.start);
    return span > 0 ? span : 0;
}
static bool m_rt_range_contains(MRange range, int64_t value) {
    if (range.inclusive) return value >= range.start && value <= range.end;
    return value >= range.start && value < range.end;
}
static MStr *m_rt_range_to_text(MRange range) {
    MBuf out = {0};
    MStr *start = m_text_of_int(range.start);
    MStr *end = m_text_of_int(range.end);
    m_buf_push(&out, start->data, start->len);
    m_buf_push(&out, range.inclusive ? "..=" : "..", range.inclusive ? 3 : 2);
    m_buf_push(&out, end->data, end->len);
    return m_buf_text(&out);
}
