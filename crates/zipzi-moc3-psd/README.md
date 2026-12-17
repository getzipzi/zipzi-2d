# zipzi-moc3-psd

Exports the default parameter pose as an 8-bit RGB PSD. ArtMeshes become raster layers, including hidden meshes. Parts become folders, with interleaved groups split to preserve drawing order. Clipping becomes editable grayscale masks at the exported pose. Rigging and keyforms remain in the source model.

```sh
cargo run --locked -p zipzi-moc3-psd -- model.model3.json model.psd
cargo run --locked -p zipzi-moc3-psd -- model.moc3 model.psd --texture 0=texture_00.png
```

Use `from_model3_file`, `from_moc3_file` or `from_document` from Rust. In the Editor use **File → Export → Layered PSD…**. Provide all referenced textures.
