#include "host.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <pthread.h>

static void *other_owner(void *ptr) {
    int32_t local = zz_bytes(4);
    assert(local > 0 && zz_drop(*(int32_t *)ptr) == -1);
    assert(zz_drop(local) == 0);
    return NULL;
}

int main(int argc, char **argv) {
    assert(argc == 2);
    FILE *f = fopen(argv[1], "rb");
    assert(f && !fseek(f, 0, SEEK_END));
    long n = ftell(f);
    assert(n > 0 && n < 1 << 26);
    rewind(f);
    int32_t input = zz_bytes((uint32_t)n);
    assert(input > 0 && fread(zz_data(input), 1, n, f) == (size_t)n);
    fclose(f);
    assert(n >= 24);
    uint8_t *header = zz_data(input);
    uint8_t version = header[6];
    header[6] = 0xff;
    assert(zz_load(input) == -3);
    header[6] = version;
    pthread_t other;
    assert(!pthread_create(&other, NULL, other_owner, &input));
    assert(!pthread_join(other, NULL));
    int32_t model = zz_load(input);
    assert(model > 0 && zz_drop(input) == 0 && !zz_data(input));
    int32_t a = zz_actor(model), b = zz_actor(model);
    assert(a > 0 && b > 0 && zz_drop(model) == 0);
    int32_t small = zz_bytes(1), xy = zz_bytes(24);
    uint8_t expected[2][24];
    for (int pass = 0; pass < 2; ++pass) {
        for (int i = 0; i < 2; ++i) {
            int32_t actor = i ? b : a;
            int motion = i ^ pass;
            assert(!zz_select(actor, motion));
            assert(zz_advance_to(actor, 0.5) == 24);
            assert(zz_copy_xy(actor, small) == -2);
            assert(zz_copy_xy(actor, xy) == 24);
            uint8_t first[24];
            memcpy(first, zz_data(xy), 24);
            memset(zz_data(xy), 0, 24);
            assert(zz_copy_xy(actor, xy) == 24);
            assert(!memcmp(first, zz_data(xy), 24));
            if (!pass) memcpy(expected[motion], zz_data(xy), 24);
            else assert(!memcmp(expected[motion], zz_data(xy), 24));
        }
    }
    assert(memcmp(expected[0], expected[1], 24));
    assert(!zz_drop(a) && zz_drop(a) == -1);
    assert(!strcmp(zz_error(-1), "invalid handle"));
    assert(zz_advance_to(b, 0.75) == 24);
    assert(!zz_drop(b) && !zz_drop(xy) && !zz_drop(small));
    return fwrite(expected, 24, 2, stdout) == 2 ? 0 : 1;
}
