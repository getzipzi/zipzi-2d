# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native Zipzi rigs and clips. `SpineSource::open` locates the adjacent atlas and its texture pages. For JSON projects without an atlas it resolves the referenced PNGs in the project's relative `skeleton.images` directory, including sequence frames. Callers supply image assets to `resolve_atlas_regions` and pass the resulting regions to `import_animation`.

The file importer and SDK `Commands::import_spine` accept original atlas pixels and convert pages marked `pma: true` to straight alpha. The SDK retains the supplied assets for their existing users. Lower-level callers of `resolve_atlas_regions` supply straight-alpha image assets.

```sh
cargo test --locked -p zipzi-spine
```
