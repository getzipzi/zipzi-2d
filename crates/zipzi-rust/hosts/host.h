#ifndef ZIPZI_EXAMPLE_HOST_H
#define ZIPZI_EXAMPLE_HOST_H
#include <stdint.h>
/* Example only. Build with the matching Rust library. CPU sampling and XY
   copy have no negotiated ABI version. The model decoder checks its own
   version and schema. Negative results denote invalid handles (-1), buffer
   limits (-2), invalid data or inputs (-3), and caught panics (-4).
   Positive handles are thread-local and must be released by their owner.
   Loading retains no input buffer. Each actor retains its model. */
int32_t zz_bytes(uint32_t length);
/* The returned address belongs to the buffer until zz_drop(buffer).
   Copying XY overwrites the prefix reported by zz_copy_xy. */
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
