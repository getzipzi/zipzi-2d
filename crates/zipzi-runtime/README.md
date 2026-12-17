# zipzi-runtime

Resident host for SDK sessions, jobs and history. The owner thread installs results. Workers receive isolated Drafts, sourced snapshots or prepared I/O and return a Completion.

## Authoring and dispatch

Drafts start from an exact published version. Admission failures preserve the Draft, while accepted command failures end it. Deliver every accepted work item's Completion to its owning Runtime, including after cancellation or client release. Results keep their captured source. Re-subscribe after an `EVENT_GAP`.

## Native project work

Open prepares and validates replacement content before the owner installs it. Save reserves a destination and holds the session's save permit while published reads continue. A published file's receipt must update the session even if cancellation arrives late. Client release ends its Drafts and cancels its work. The session remains resident until explicitly closed.

## Domain tasks

Sampling and observation use a single Published or Draft source. GPU observation depends on host support. Job blobs hold bulk output and can outlive the job while a reader retains them. [Lifetimes and recovery](../zipzi-python/client/python/zipzi/docs/lifecycle.md) · [Runtime protocol reference](../zipzi-python/client/python/zipzi/docs/reference/runtime.md)

## Focused tests

```sh
./tools/test-sdk.sh runtime
cargo test --locked -p zipzi-runtime --features gpu-observation --lib
```

The GPU gate requires a usable device. The optional `deepseek_roundtrip` target needs the [local DeepSeek model](../../models/README.md).
