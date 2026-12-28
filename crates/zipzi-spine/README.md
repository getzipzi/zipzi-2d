# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native rigs and clips. `SpineSource::open` resolves the atlas and its textures, or the JSON project's relative image directory. The Editor preserves source slots by default. Import Settings can merge eligible single-mesh slots.

For Spine-Unity exports, open the `.skel.bytes` or `.json` skeleton alongside its matching `.atlas.txt` and page images. For `hero.skel.bytes`, the importer looks for `hero.atlas`, then `hero.atlas.txt`, then `hero.skel.atlas`. Text atlases must match the skeleton name exactly. UnityFS AssetBundles cannot be imported directly.

Bone timelines may start with ordered negative-time keys if a key at zero supersedes them. A manual Slider can sample those earlier keys. Import rejects such Slider targets because native motion keys require nonnegative times.

File and SDK imports convert premultiplied atlas pages to straight alpha. Explicit page `pma` takes precedence. The default for unmarked pages is premultiplied through 4.2 and straight from 4.3. Low-level callers of `resolve_atlas_regions` supply straight-alpha images.

`export::plan` prepares Spine JSON, atlases and texture references from a frozen scene. Output defaults to 4.3.26, with 4.2.43 for rigs relying on legacy no-scale constraint evaluation. [Export support and limits](../../docs/archive/plans/spine-export.md)

The export version preference defaults to Auto. A manual selection overrides only the JSON `skeleton.spine` label. It does not change the encoder, convert the data, or guarantee compatibility. A reader may reject a mismatched file.

On mesh import, small negative weights are clamped only when the total
negative magnitude and the deviation of the original sum from one are each
at most `1e-4` per vertex. The remaining weights are normalized. All influence
slots are retained for deform timelines. Nonnegative rows are unchanged.

Strict export remains the default. Python callers can set `bake=True` on both `Session.preflight_export` and `Session.export`. Enable Function baking in the editor’s Spine JSON preferences to use the same bake policy for preflight and publication. For directly representable rigs the exporter can bake motion calls targeting bone channels, slot colors and constraint values. Strict export also reports native continuous Bézier intervals on these channels and on source deform progress. Imported uniform cubics retain their Spine controls.

With baking enabled, direct continuous intervals keep their endpoints. The exporter checks each span between frame ticks at one quarter, one half and three quarters. When a sample differs from the linear edge by more than `1e-4 × max(1, abs(end_value - start_value))`, it inserts the three samples. This bounded refinement does not guarantee an error limit between samples. Deform error is measured in interpolation progress before applying vertex offsets.

For rigs with unsupported procedural drivers, expressions, image sequences or complex topology it samples native playback at clip FPS, including the endpoint. Fade-in and fade-out remain playback metadata. Loops hold their last frame for one extra frame interval.

The final-pose path stores solved transforms under an identity root and retains mesh triangles and bind weights. It writes residual vertex deformations, slot colors, frame attachments and draw order changes. Screen tint is represented with a two-color ramp. The result captures the evaluated default skin. Original hierarchy, live controls, editable constraints and alternate-skin behavior remain in the native project. Mesh holes rely on the runtime triangle list and do not have an editable single hull. Missing assets, face culling and unsupported compositing such as texture masks still block publication.

Expressions use the longest clip duration and highest frame rate, defaulting to one second at 30 FPS. Each looping motion also gets a separate version with each shared-call expression activated at the start. These combinations preserve control effects that may be invisible in the neutral pose. Interpolation between sampled frames and 8-bit tint quantization can introduce small differences.

Run the local end-to-end regression when the source model is available.

```sh
cargo test --locked -p zipzi-project --test spine_workflows demon_slayer_final_pose_publication_and_playback -- --ignored
```

```sh
cargo test --locked -p zipzi-spine
cargo test --locked -p zipzi-project --test function_native slider::
```

The SDK CI Linux job also loads an exported skeleton with official spine-csharp 4.3.
To run it locally, install .NET SDK 10 and check out EsotericSoftware/spine-runtimes
at the revision pinned in `.github/workflows/rust.yml` under `third_party/spine-runtimes`.

```sh
cargo test --locked -p zipzi-spine --test bones export_loads_in_spine_csharp -- --ignored --exact
```
