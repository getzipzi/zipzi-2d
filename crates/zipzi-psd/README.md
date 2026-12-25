# zipzi-psd

Imports layered 8-bit RGB PSD version 1 into a frozen `DocumentState` and owned PNG assets. Raster layers become rectangular meshes. Layer names, positions, order, visibility, opacity and supported blend modes are retained under a root Part.

- **Masks.** Bitmap masks bake into texture alpha by default. Use `import_psd_with_masks(bytes, true)` for independently editable mask meshes. The Python equivalent is `v.ImportFormat.PSD_EDITABLE_MASKS`.
- **Compatibility.** Supports Normal, Multiply and Linear Dodge. Unsupported masks, blend modes, effects, adjustments and clipping configurations produce diagnostics. Text, vector and placed layers require raster pixels. Input is capped at 512 MiB.
- **Publishing.** `zipzi_project::ProjectImporter::import_psd` captures assets in a ResourceView. The caller decides when to publish into an SDK session.

```sh
cargo test --locked -p zipzi-psd
```
