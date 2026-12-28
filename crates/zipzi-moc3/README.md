# zipzi-moc3

Encodes, decodes, inspects and imports Cubism MOC3 models. Low-level decoding preserves source texture slots and UVs. [Project import](../zipzi-project/README.md#import-artwork) extracts independent artwork.

Model3 sidecars preserve Zipzi cursor mappings in `ZipziCursorPreview`. An empty value preserves an explicitly cleared mapping.

Import rejects MOC3 and Model3 files with X or Y reflection enabled on any ordinary Rotation keyform. The safety report identifies the first affected Rotation, keyform and axis under `rotation_reflection`. Export writes zero for both switches.

Import converts each supported Rotation to a length-zero Bone with direction inheritance. The zero-angle handle points up through a +90 degree display rotation. Evaluation and export use the original axes. Model-space coordinates use pixels per unit. Bone-local pivots retain source units and children of a Warp use UVs. `Bone.scale_unit` preserves scale conversion for BlendShape limits. A source table becomes one call with separate property outputs. Both scales read the same output. Export checks whether a joint table can reproduce every sample before reversing these conversions.

```sh
cargo test --locked -p zipzi-moc3
```
