# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native Zipzi rigs and clips. `SpineSource::open` locates the adjacent atlas and its texture pages. For JSON projects without an atlas it resolves the referenced PNGs in the project's relative `skeleton.images` directory, including sequence frames. Callers supply image assets to `resolve_atlas_regions` and pass the resulting regions to `import_animation`.

`import_animation_with_options` can fold an always-selected single-mesh Slot into its Mesh. It
moves the setup and animated draw priorities onto the Mesh, preserves its skinning influences,
and retains Slots needed for attachment selection, color animation, sequences or linked deforms.
Rigs with clipping attachments retain their slots so clipping can follow the animated draw order.
The Editor preserves source slots by default. Enable merging under Preferences → Import Settings.

The file importer and SDK `Commands::import_spine` accept original atlas pixels and convert premultiplied pages to straight alpha. An explicit `pma` field takes precedence for each page. For unmarked pages, the default follows the Spine-Unity workflow for the skeleton version: premultiplied through 4.2 and straight from 4.3. For a different source texture workflow, set the fallback in Preferences → Import Settings or declare `pma` on each atlas page. The SDK retains the supplied assets for their existing users. Lower-level callers of `resolve_atlas_regions` supply straight-alpha image assets.

Spine 4.3 Slider constraints resolve the target motion by ID. Manual time, bone-driven time and Mix are sampled in constraint order. Targets can write bone components, slot colors and attachment sequences. Events remain silent. Unsupported writes fail at binding. Run `cargo test --locked -p zipzi-spine --test slider` for the small fixtures and `cargo test --locked -p zipzi-project --test function_native slider::` for both Diamond originals. Sequence image export remains unsupported.

`export::plan` checks the frozen native scene and clips and builds editable Spine JSON, atlas and texture references. The output uses Spine 4.3.26 by default. Imported Spine 4.2 rigs whose no-scale bones depend on legacy applied-local constraint evaluation export as Spine 4.2.43. Project publishes the corresponding PNGs from the captured resource view. See the [supported features and acceptance checks](../../docs/plans/spine-export.md).

```sh
cargo test --locked -p zipzi-spine
```
