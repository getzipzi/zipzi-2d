# zipzi-core

Owns the immutable model, geometry, deformation and scene evaluation. `OwnedDocument` is the decoding input. `DocumentBuilder` validates typed writes and freezes a new `DocumentState` with a `WriteSet`. Failed writes prevent freezing. Net-zero edits preserve content identity. [SDK](../zipzi-sdk/README.md) owns publication and history and [Project](../zipzi-project/README.md) owns image resources.

- [State and builders](src/state.rs) store stable object identities, geometry and typed records.
- [Function data](src/state/function_data.rs) stores definitions and instances. [Function programs](src/function/program.rs) validate nested calls and resolve the requested output paths.
- [Evaluation](src/evaluation.rs) samples frozen sources. Ordinary shape samples and mesh vertex identities drive grid layout. Pose-only writes can reuse admitted layout when the underlying identities and topology remain valid.
- [Model validation](src/model_validation.rs) implements shared domain rules and conversion limits. See [Function implementation records](../../docs/archive/plans/README.md) for model evolution and regression evidence.

```sh
cargo test --locked -p zipzi-core
cargo test --locked -p zipzi-core --lib state::frame_payload::tests
```

The focused gate compares incremental form updates against full validation and evaluation.

## Shared playback

Drawing preparation projects groups and mesh indices. A frozen `PreparedRig`
holds the [Eval skeleton binding](../zipzi-eval/src/model/topology.rs) consumed
by the SDK. Core validates part ownership, keeps the ordered authoring
solvers, and projects full frames, selection and observation data.
