# zipzi-observe-backend

Selects GPU dependencies for [observation](../zipzi-observe/README.md). Defaults are Metal on macOS, D3D11 on Windows and wgpu elsewhere. Enable `wgpu-backend` for comparison. CPU planning remains independent of GPU dependencies.

```sh
uv run --locked python tools/test_tools.py -p test_runtime_dependencies.py
```
