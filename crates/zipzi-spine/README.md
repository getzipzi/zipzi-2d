# zipzi-spine

Imports Spine 3.5–3.8 and 4.0–4.3 JSON and binary skeletons into native rigs and clips. `SpineSource::open` resolves the atlas and its textures, or the JSON project's relative image directory. The Editor preserves source slots by default. Import Settings can merge eligible single-mesh slots.

File and SDK imports convert premultiplied atlas pages to straight alpha. Explicit page `pma` takes precedence. The default for unmarked pages is premultiplied through 4.2 and straight from 4.3. Low-level callers of `resolve_atlas_regions` supply straight-alpha images.

`export::plan` prepares Spine JSON, atlases and texture references from a frozen scene. Output defaults to 4.3.26, with 4.2.43 for rigs relying on legacy no-scale constraint evaluation. [Export support and limits](../../docs/archive/plans/spine-export.md)

```sh
cargo test --locked -p zipzi-spine
cargo test --locked -p zipzi-project --test function_native slider::
```
