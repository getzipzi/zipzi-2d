# Function v4 smile

[smile-v57.zipzi](smile-v57.zipzi) is the upgraded [v55 Joy project](../function_v3/joy-v55.zipzi)
with one new Cheek parameter and a dual-output SmileResponse call. The eye
application keeps its ID and position. With Joy at 1, EyeOpen at 0.5 and
strength at 0.5, both EyeOpen and Cheek resolve to 0.4 before physics.

SHA-256 is `d73ae856397f15932b1970210fed77672d2f7950d319c13ba5abf45608804e0b`.
The fixture is frozen. Compare graph IDs, resources, keys and samples on
round-trip. Regeneration can assign different archive metadata or object IDs.

## Cross-build check

Build [function_roundtrip](../../crates/zipzi-sdk/examples/function_roundtrip.rs)
with `cargo build --locked -p zipzi-sdk --example function_roundtrip` at
`20e7a7ba7` (A) and at the SDK command revision (B). Keep the executables
separately. Run these operations with new destinations. Each operation
reopens the file and compares its graph and host data.

| Build | Input | Operation | Result |
| --- | --- | --- | --- |
| A | Original Joy | `upgrade` | v57 copy, original intact |
| B | Copy | `smile` | The frozen fixture above |
| A | Smile | `edit-narrow` | Shared gain endpoint at 0.25 |
| A | Edited copy | No operation | Same graph and samples |
| B | Edited copy | `dynamic` | Strength follows Joy |
| B, then A | Dynamic copy | No operation | Same graph and samples |

The example prints EyeOpen for a base value of 1. At Joy 1 the expected
eye values are 0.6, 0.8, 0.7, 0.7, 0.4 and 0.4 respectively. The two
edited outputs keep the same caller. The [SDK tests](../../crates/zipzi-sdk/tests/function_v4.rs)
also exercise the unmodified gain curve, a 0.5 base, the original particle
trajectory, signature edits, dormant callers and Undo.
