/* The C test for morrowmath. build.sh compiles and runs this file. */
#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "morrowmath.h"

int main(void) {
    assert(morrow_mul(6, 7) == 42);
    assert(morrow_mul(-3, 4) == -12);
    assert(morrow_clamp(5, 0, 10) == 5);
    assert(morrow_clamp(-1, 0, 10) == 0);
    assert(morrow_clamp(11, 0, 10) == 10);
    assert(morrow_clamp(5, 10, 0) == 0);

    const int64_t values[] = {1, 2, 3, 4};
    assert(morrow_sum(values, 4) == 10);
    assert(morrow_sum(NULL, 4) == 0);
    assert(morrow_sum(values, 0) == 0);

    assert(strcmp(morrow_math_version(), "morrowmath 1.0.0") == 0);

    printf("c library test: ok\n");
    return 0;
}
