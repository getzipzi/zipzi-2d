# zipzi-moc3

Encodes, decodes, inspects and imports Cubism MOC3 models. Low-level decoding preserves source texture slots and UVs. [Project import](../zipzi-project/README.md#import-artwork) extracts independent artwork.

Model3 sidecars preserve Zipzi cursor mappings in `ZipziCursorPreview`. An empty value preserves an explicitly cleared mapping.

Import applies pixels-per-unit conversion to model-space geometry and retains Rotation-local lengths and Warp-local UVs. `Transform.rotation_scale_unit` preserves scale conversion for BlendShape clamp limits. Export reverses the conversions.

```sh
cargo test --locked -p zipzi-moc3
```
