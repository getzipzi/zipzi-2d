# zipzi-project

Loads and saves native projects, captures immutable image resources and publishes interchange outputs. `ProjectIo` pairs frozen `DocumentState` with a validated `ResourceView`. `ProjectImporter` returns frozen content, resources and protected input paths for the caller to publish.

## Native project container

The editable project is a single `.zipzi` ZIP file. On this branch, Save and Save As write document v53. Supported historical documents open without changing the original, with the v25–37 exception for legacy skeletal attachments. [Native format, compatibility and atomic publication](FORMAT.md)

## Import artwork

Model3/MOC3, CMO3/CAN3 and Spine imports extract packed pages into owned per-Mesh images and rebase UVs. Vertex identities, topology and keyforms remain intact. Spine sequence frames use their own UVs. Low-level format decoders preserve source pages and UVs. [Artwork extraction and export behavior](FORMAT.md#import-artwork)

## Test

```sh
cargo test --locked -p zipzi-project --lib
cargo test --locked -p zipzi-project --test native_compatibility --test authoring_formats
```

See the [format reference](FORMAT.md) for filesystem and resource checks.
