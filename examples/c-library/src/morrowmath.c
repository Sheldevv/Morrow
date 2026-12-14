/* morrowmath — implementation of the header in ../headers/morrowmath.h. */
#include "morrowmath.h"

int64_t morrow_mul(int64_t a, int64_t b) {
    return a * b;
}

int64_t morrow_clamp(int64_t value, int64_t low, int64_t high) {
    if (low > high) {
        /* A reversed range has no valid value; return the upper bound. */
        return high;
    }
    if (value < low) {
        return low;
    }
    if (value > high) {
        return high;
    }
    return value;
}

int64_t morrow_sum(const int64_t *values, size_t count) {
    int64_t total = 0;
    if (values == NULL) {
        return 0;
    }
    for (size_t index = 0; index < count; index += 1) {
        total += values[index];
    }
    return total;
}

const char *morrow_math_version(void) {
    return "morrowmath 1.0.0";
}
