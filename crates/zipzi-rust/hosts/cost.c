/* Serial batch costs for the example ABI. Use an optimized build with assertions enabled. */
#if !defined(__APPLE__)
#define _POSIX_C_SOURCE 200809L
#endif
#include "host.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static uint64_t now(void) {
#ifdef __APPLE__
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
#else
    struct timespec t;
    int result = clock_gettime(CLOCK_MONOTONIC, &t);
    assert(result == 0);
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
#endif
}
static int compare(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}
static void measure(const char *path, int32_t model, int n) {
    int32_t actors[16], sizes[16];
    int32_t out = zz_bytes(8 << 20);
    assert(out > 0);
    for (int i = 0; i < n; ++i) {
        actors[i] = zz_actor(model);
        int status = zz_select(actors[i], 0);
        assert(status == 0);
    }
    uint64_t eval[240], copy[240], bytes = 0;
    for (int pass = 0; pass <= 5; ++pass) {
        for (int tick = 1; tick <= 48; ++tick) {
            uint64_t start = now();
            for (int i = 0; i < n; ++i) {
                sizes[i] = zz_advance_to(actors[i], tick / 60.);
                assert(sizes[i] >= 0);
            }
            uint64_t split = now();
            for (int i = 0; i < n; ++i) {
                int32_t count = zz_copy_xy(actors[i], out);
                assert(count == sizes[i]);
                if (pass) bytes += count;
            }
            uint64_t end = now();
            if (pass) {
                int k = (pass - 1) * 48 + tick - 1;
                eval[k] = split - start;
                copy[k] = end - split;
            }
        }
    }
    qsort(eval, 240, sizeof(*eval), compare);
    qsort(copy, 240, sizeof(*copy), compare);
    printf("%s,%d,%llu,%llu,%llu,%llu,%.2f\n", path, n,
           (unsigned long long)eval[119], (unsigned long long)eval[227],
           (unsigned long long)copy[119], (unsigned long long)copy[227], bytes / 240.);
    for (int i = 0; i < n; ++i) zz_drop(actors[i]);
    zz_drop(out);
}
int main(int argc, char **argv) {
    puts("model,actors,eval_p50_ns,eval_p95_ns,copy_p50_ns,copy_p95_ns,bytes_per_frame");
    for (int i = 1; i < argc; ++i) {
        FILE *f = fopen(argv[i], "rb");
        assert(f);
        fseek(f, 0, SEEK_END);
        long n = ftell(f);
        assert(n > 0 && n < 1 << 26);
        rewind(f);
        int32_t input = zz_bytes((uint32_t)n);
        assert(input > 0);
        assert(input > 0);
        size_t count = fread(zz_data(input), 1, n, f);
        assert(count == (size_t)n);
        fclose(f);
        int32_t model = zz_load(input);
        assert(model > 0);
        zz_drop(input);
        measure(argv[i], model, 1);
        measure(argv[i], model, 16);
        zz_drop(model);
    }
}
