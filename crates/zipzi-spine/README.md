# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native Zipzi rigs and clips. `SpineSource::open` locates the adjacent atlas and its texture pages. For JSON projects without an atlas it resolves the referenced PNGs in the project's relative `skeleton.images` directory, including sequence frames. Callers supply image assets to `resolve_atlas_regions` and pass the resulting regions to `import_animation`.

`import_animation_with_options` can fold an always-selected single-mesh Slot into its Mesh. It
moves the setup and animated draw priorities onto the Mesh, preserves its skinning influences,
and retains Slots needed for attachment selection, color animation, sequences or linked deforms.
The Editor preserves source slots by default. Enable merging under Preferences → Import Settings.

The file importer and SDK `Commands::import_spine` accept original atlas pixels and convert pages marked `pma: true` to straight alpha. The SDK retains the supplied assets for their existing users. Lower-level callers of `resolve_atlas_regions` supply straight-alpha image assets.

`export::plan` checks the frozen native scene and clips and builds the editable Spine 4.3.26 JSON, atlas and texture references. Project publishes the corresponding PNGs from the captured resource view. See the [supported features and acceptance checks](../../docs/plans/spine-export.md).

```sh
cargo test --locked -p zipzi-spine
```
