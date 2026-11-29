/* Reference counter lowering; not an Atto compiler-generated guest. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <limits.h>

static uint32_t bank[2];
static void hit(unsigned i) {
    if (bank[i] != UINT32_MAX) ++bank[i];
}
static int ordinary(int value) { return value < 0 ? -1 : 42; }
static int instrumented(int value) {
    if (value < 0) { hit(0); return -1; }
    hit(1); return 42;
}
int main(void) {
    const uint32_t seeds[] = {0, 1, INT32_MAX, UINT32_C(2147483648), UINT32_MAX-2, UINT32_MAX-1, UINT32_MAX};
    unsigned schedules = 0;
    for (unsigned a=0; a<7; ++a) for (unsigned b=0; b<7; ++b)
        for (unsigned mask=0; mask<32; ++mask) {
            uint64_t expected[2] = {seeds[a], seeds[b]};
            bank[0] = seeds[a]; bank[1] = seeds[b];
            for (unsigned k=0; k<5; ++k) {
                unsigned i = (mask>>k)&1u;
                int v = i ? 0 : -1;
                if (instrumented(v) != ordinary(v)) abort();
                if (expected[i] < UINT32_MAX) ++expected[i];
                if (bank[0] != expected[0] || bank[1] != expected[1]) abort();
            }
            ++schedules;
        }
    printf("%u/%u native reference schedules passed; %u hit comparisons\n", schedules, schedules, schedules*5);
    return 0;
}
