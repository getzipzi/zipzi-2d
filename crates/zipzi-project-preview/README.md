# zipzi-project-preview

Bounded static preview reader for native `.zipzi` files. `read_preview` reads only the ZIP index, `format.json` and `preview.png`. The advisory preview is an RGBA8 PNG with declared dimensions and SHA-256, limited to 1024 × 1024 and 8 MiB encoded. The native Shell can fall back to its file icon if the image is absent or rejected.

[Callback-based C ABI](include/zipzi_preview.h) · [Native Shell frontends and registration](../../native/project-preview/README.md)

```sh
cargo test --locked -p zipzi-project-preview
```
