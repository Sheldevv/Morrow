/* morrowmath — a small C library packaged as a Morrow native library. */
#ifndef MORROWMATH_H
#define MORROWMATH_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Multiply two 64-bit signed integers. */
int64_t morrow_mul(int64_t a, int64_t b);

/* Clamp `value` to the inclusive range [low, high]. */
int64_t morrow_clamp(int64_t value, int64_t low, int64_t high);

/* Sum `count` values. A NULL pointer or a zero count returns 0. */
int64_t morrow_sum(const int64_t *values, size_t count);

/* Version string of this build. */
const char *morrow_math_version(void);

#ifdef __cplusplus
}
#endif

#endif /* MORROWMATH_H */
