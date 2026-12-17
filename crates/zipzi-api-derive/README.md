# zipzi-api-derive

Compile-time derives for [Contract API shapes](../zipzi-contract/README.md). `ApiShape` and `ApiFields` export selected Rust types, serde representations, defaults and field documentation for the Python generators. Unsupported serde representations fail at compile time.

```sh
uv run --locked python tools/test_tools.py -p test_python_codegen.py
uv run --locked python crates/zipzi-python/tools/generate.py --check
```
