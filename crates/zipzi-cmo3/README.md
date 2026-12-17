# zipzi-cmo3

Imports and exports editable Cubism CMO3 models and CAN3 animations in Rust. Export targets the Cubism Editor 5.3 schema. Production encoding runs independently of Cubism Editor, Java and the native Cubism SDK.

Use `encode_cmo3` to build a model artifact, `encode_can3` for animation and the [Project adapters](../zipzi-project/README.md) for file I/O and owned resources. [Interchange APIs, supported data and validation](INTERCHANGE.md) · [Expression semantics](EXPRESSION-SEMANTICS.md)

```sh
cargo test --locked -p zipzi-cmo3
cargo test --locked -p zipzi-project --test authoring_formats
```
