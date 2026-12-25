#ifndef ZIPZI_EXAMPLE_HOST_H
#define ZIPZI_EXAMPLE_HOST_H
#include <stdint.h>
/* Handles are positive and thread-local. Negative results are errors.
   Only the creating thread may use or release a handle. */
int32_t zz_bytes(uint32_t length);
uint8_t *zz_data(int32_t buffer);
int32_t zz_load(int32_t buffer);
int32_t zz_actor(int32_t model);
int32_t zz_select(int32_t actor, uint32_t motion_index);
/* Both functions report the byte count of float32 XY pairs. */
int32_t zz_advance_to(int32_t actor, double seconds);
int32_t zz_copy_xy(int32_t actor, int32_t buffer);
int32_t zz_drop(int32_t handle);
const char *zz_error(int32_t status); /* static, never free */
#endif
