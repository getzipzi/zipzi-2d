# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native Zipzi rigs and clips. `SpineSource::open` locates the adjacent atlas and its texture pages. Callers supply image assets to `resolve_atlas_regions` and pass the resulting regions to `import_animation`.

```sh
cargo test --locked -p zipzi-spine
```
