# zipzi-contract

Defines shared authoring values, operation declarations, binary codecs and API shape metadata. Core, SDK and Runtime use the same types. Runtime binds the declarations to execution handlers.

- [Kernel identities and values](src/kernel.rs)
- [Motion curve data](src/motion_curve.rs)
- [API shape metadata](src/api_shape.rs) feeds the `authoring-schema` exporter without compiling execution packages.

Keep field semantics on Rust declarations for downstream Python generation. [Python generation](../zipzi-python/README.md#generation-and-validation)

```sh
cargo test --locked -p zipzi-contract
uv run --locked python tools/test_tools.py -p test_python_codegen.py
```
