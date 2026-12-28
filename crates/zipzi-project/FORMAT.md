# Project format and interchange

[Project API and focused tests](README.md)

## Filesystem guarantees

Saves synchronize new file contents before publication. Unix additionally attempts
directory synchronization. Windows publication reports a durability warning because
directory synchronization is unavailable; successful publication does not promise
that the directory entry survives power loss. A destination opened without delete
sharing blocks replacement; the existing destination survives and callers may retry
after releasing the handle. Project locks use a persistent lock file, with flock
on Unix and an exclusive file handle on Windows. Never delete the lock file to
resolve a busy project.

Focused native controls: `cargo test --locked -p zipzi-project --lib filesystem::tests
-- --nocapture`. Windows symlink tests require Developer Mode or the relevant
privilege and report missing coverage explicitly when unavailable. Ordinary file,
case-alias, lock and replacement tests always execute.

## Native project container

`ProjectIo` opens native ZIP container v1 with document identifier
`zipzi-project` and document versions 22, 23, 24, 47, 48, 53 and 54.
Alpha releases from 0.1.0-alpha.9 through 0.5.0-alpha.1 wrote v22.
The 0.6, 0.7, 0.8 and 0.9 alphas wrote v23, v24, v47 and v48 respectively.
Opening a historical file leaves it unchanged and allows immediate editing. Save
and Save As atomically write v54. `ProjectIo::for_upgrade_copy` requires an
unused path so the original remains available to older builds.

Versions 53 and 54 require `"texture_origin": "top_left"`. Texture coordinates
increase rightward and downward. Pixel centers are at
`((x + 0.5) / width, (y + 0.5) / height)`. Model coordinates remain Y-up.
The historical reader reflects V for each mesh and sequence frame and reverses
the manual UV boundary after its first vertex to preserve positive signed UV
area. Vertex IDs, triangle indices and Warp parameters remain unchanged.
Unmarked development v53 files require offline conversion.

The [v53 reader](src/codec/v53.rs) converts Rotation transforms to direction
Bones, resolves typed parents and expands shape grids into property columns.
Only the released v53 layout is accepted. Rotation and Warp live under
`Transform.data`. A Rotation carries its saved handle offset into
`BoneDisplay.icon_rotation`, defaulting to zero. A new Cubism import stores
+90 degrees explicitly. This offset leaves base angles, motion samples and
geometry unchanged. Surface anchors resolve the original Transform ID to
either a Bone or a Warp. The conversion covers both instances and catalog
templates. The two scale channels read one factor and share its fade timing.
Unused shape grids keep their row-major samples. For an unbound Warp grid
v53 stored no dimensions. Use the unique matching scene layout when possible,
otherwise use the closest rectangular factorization with width at least height.
An empty, unbound grid has no points and uses a single cell.

For v53 MOC3 imports, the reader checks the importer-generated document and
object IDs against the original source order. The old importer stored the
first ordinary grid cell as Setup. For unlocked objects still matching that
cell, the reader samples the grid at the saved parameter defaults. It skips
ambiguous bindings and leaves differing bases intact. BlendShape deltas stay
in Character. The recovery runs in memory on v53 load only. Saving a v54
copy persists the resulting bases.

The [Function codec](src/codec/functions.rs) reads the complete layout,
including the required `function_catalog` and stage registrations. Version 54
unifies Rotation deformers and Bones. This changes the scene layout and
property targets, so the released v53 reader cannot open v54 files.
Bone channels in v54 accept ordinary numeric motion curves with automatic
smoothing, inverse steps and frame sampling. A shared definition owns the
keys. Each call keeps its own key aliases, fades and extensions in
`track_properties`. Frame steps use the owning clock's FPS.

Versions 55 through 61 are unassigned and available for future formats,
starting with v55. The abandoned Function experiments reserve no numbers.

The pre-Function reader stops at v48. The [v48 writer](tests/support/v48/encode.rs)
only constructs test inputs.

The `function_graph` stores definitions and instances. The character exposes
controls as inputs. Motion instances connect clocks to curves and timelines.
Every numeric curve definition has a required `before_first` field.
`evaluate` uses the first interval and `inactive` contributes nothing before
the first key. An `initial` key and each segment's `end` key carry an ID,
time and value. Standalone mappings include an explicit signature.
`bezier` stores controls for a continuous cubic. `uniform_cubic` stores two
controls for ten equal parameter steps. Its nine interior points are derived
at preparation. A `sampled` interval stores ordered `interior` points and
a `stepped` flag. An empty `interior` with `stepped` false retains the original
single-edge f32 arithmetic of imported linear keys. Imported time reversals inside an interval and tied keys
retain their original order. No curve-level `sampling` field is accepted.

Each motion's required `track_properties` map identifies direct track uses
by application ID, even if a track has no local metadata. It holds key
aliases, fades and extensions independently of the shared definitions.
Nested calls, time mappings and event streams are outside this map.
An optional `skeletal_binding` retains a named binding even without keys.
Earlier development layouts with `curve_properties` or scalar timelines
are unsupported.

Call arguments reference parent inputs, typed constants or local outputs.
The catalog stores reusable composite names, output labels and suggested
targets. A binding owns its generated leaf under `mesh/`, `scene/`, `weights/`,
`constraint/`, `delta/`, `glue/` or `offscreen/` followed by a canonical UUID.
After validation, opening a project or removing the last use releases these
leaves when their kind and output ports match the generated layout. Custom
definitions, catalog entries and calls from dormant composites are preserved.

Mesh, Bone and Warp properties use a `table` definition with one list of `axes`, a `sampling`
rule and an `outputs` map keyed by stable port ID. A scalar column owns its
unit. A position column owns its vertex order. Each column stores one value
per Cartesian slot, with the first assigned axis varying fastest. Unassigned
axes retain their samples and contribute no coordinate. No assigned axes
means zero cells.

A `mesh_domain` application reads the derived `$domain` port. Its ID retains
the ordinary binding identity. The character exports each applied column
separately and connects it to a `property` application. Membership follows
the actual call path and mesh target. A private column retains its sampling
rule, axes, sample IDs and argument mapping when split from the group.
Calls that share one table also share its axis and sample IDs. Each call
provides its own argument mapping. The reader validates even unused
outputs and rejects mixed layouts.
A `shape_domain` application identifies a Bone or Warp call. Its `enable`
flag indicates which call controls out-of-range visibility. When properties
are split off, they keep their own table, call and exported ports. Only the
original visibility rule can disable the branch. Each connected property
selects one output. Several properties can read the same port. An unbound
property takes its setup value.

A Bone table can store pivot X and Y as f64 coordinates, rotation in degrees,
two scales, two shears and seven appearance
components. A Warp stores its entire local lattice in one `warp_points`
column with fixed `rows` and `columns`. Each cell has row-major positions
and an optional Bezier controller. Its seven appearance components occupy
independent scalar columns.

The reader accepts disabled X/Y reflection switches on older Rotation poses,
original shapes and keyforms. An enabled switch or any v53 Rotation reflection
target fails with `UNSUPPORTED_FEATURE`, including constant zero, all-zero
tracks and unused templates. Unified Bone poses reject reflection fields
both in setup and in original snapshots. The writer omits these fields.
Signed scales remain supported.
The SDK command and query fields are independent of this archive layout.

A `property` target pairs a typed `key` with a `contribution`. Parameter
overwrite, addition and multiplication use `absolute`, `offset` and `factor`
respectively. A parameter or bone
application can supply a `weight` argument. Omission gives full strength.
The same key addresses a local motion track. Its channel determines the
motion contribution. Warp keys carry the lattice dimensions, row-major
local offsets, time, key ID and optional Bezier controller. The lattice
must match the receiving Warp.

Delta bindings store the constraint mix, with historical inputs converted to Minimum.
A Slider owns an instance whose root calls the motion definition. The reader
verifies the binding before projecting the motion ID for rig authoring.
Animation tracks take precedence over character constraint inputs.

The [stage codec](src/codec/functions/stages.rs) stores expression
contributions, physics rigs, Pose groups, effect and preview mappings, and
skeletal solvers in the graph. Registrations refer to stage roots. Shared
rigs keep local driver, node and output identities. The reader verifies
that the recovered bindings reproduce the stored graph. Breath presets and
blink timing persist, while activations, particles and solver history live
in playback sessions.

Opening v22 converts its four
motion segment kinds in memory, preserving key IDs, explicit Bezier controls,
and imported motion3 provenance. Frame stepping defaults to Off.
MotionSync references and captured settings files survive native save and runtime package publication. New Spine imports store the two Bézier controls for each curved
channel interval and derive the nine playback samples from those controls.
Existing sampled curves retain their ordered points through save and reopen.
The v22–v24 reader handles grouped Mesh `properties` and `animation_assets`.
The v47–v48 reader handles the flattened layouts, including typed BlendShape
`keyforms`. The current writer stores these samples in the corresponding functions.

The flat layout persists independent sibling order for the Part, Deformer and Bone trees.
Part and Deformer order can include Bones interleaved with scene objects.
Bone Tree order is stored in `hierarchy_order.skeleton` and leaves Slot draw priorities intact.

The flat layout supports Slot visibility and locks in `editor_state.objects`.
It stores all motion tracks in one `tracks` array. Each record has a
`kind` and a stable `id`. Target-keyed records carry the target ID directly.
Curves retain their relative execution order. `track_order` retains the explicit
display order of ordinary curves. The optional clip-level `binding_name`
preserves named skeletal bindings even for empty motions. Expression source
scenes use the same layout. Older documents retain their authored track and key
IDs, interpolation, event order and opaque-source fingerprints when resaved.

Bone parents, rigid Mesh parents, Bone Tree owners and skinning influences
can reference bones in any Part. A bone retains its optional Part, independent
of its geometric parent. The `part_visibility` flag controls whether that Part
also contributes to branch visibility.
A Slot and its Mesh members share the Slot bone’s Part for drawing.
A Slot stores switchable Mesh references and control shapes in its `members` array.
Skin entries resolve a Slot and placeholder to the geometry's `target_id`.
Imported packed deforms and native Mesh edits retain
their individual tracks when they target the same Mesh.

Slots store their numeric setup draw order. Stepped keys store priorities by Slot ID in
`values` and by independent Mesh ID in `mesh_values`. Each key replaces both
override maps. A Mesh with no override uses its ordinary evaluated priority.
For a merged weighted Mesh, `hierarchy_order.mesh_bone_owners` records its
Bone Tree owner separately from geometry. Since v54, Mesh, Bone and Warp
use `parent_id` with `{"kind":"warp","value":"…"}` or
`{"kind":"bone","value":"…"}`. A missing or null parent places the object
in model space. A Bone directly below a Warp stores its pivot in UV space.
The `transforms` collection contains only Warp records.

Opening v22–v24 reads the historical Mesh `deformer_id` and Transform
`parent_id`. The v47–v48 reader resolves tagged `geometry_parent` records
in the source namespaces first. In all five versions, each Rotation becomes
a length-zero direction-inheriting Bone. Its uniform scale column drives
both axes. An explicit handle angle becomes the Bone display rotation.
Without a stored angle these older projects keep their original X-axis
reference. Length and reference-scale settings are discarded. Existing skeletal bones retain their lengths. Their old pose
samples become seven columns on one shared layout. Original binding IDs,
axis order and sample IDs survive both conversions.

Meshes and control shapes own their skinning bindings. A weighted Mesh or
Warp with a geometry parent stores a fixed six-number reference frame
(origin, X axis, Y axis, each in model XY). The inverse of this frame maps
skinned points to parent space before applying the current Bone or Warp
once. Model-space meshes and control shapes omit the reference. Only
bones without Warp ancestors are eligible as influences.

A Warp can store `warp_skinning` with its cell counts (`rows`, `columns`),
setup lattice (`setup`) and weighted `binding`. Point IDs start at 1 in
row-major order, with `columns + 1` points per row. Local shape and motion
offsets relative to the setup lattice are skinned before applying the parent.
Unbound Warps omit this field.

Native Mesh keys address each bone influence
by its stable ID. Mesh-local deform keys address vertices by ID.
Skeletal timelines and keys have stable IDs. Motions own skeletal tracks
and event payloads.
Per-mesh texture addressing was introduced in v24.
Meshes without an override retain the legacy sampler behavior. The compatibility gate is
`cargo test --locked -p zipzi-project --test native_compatibility`.
An optional `preview.png` and `format.json.preview` descriptor carry a static
RGBA8 image (maximum 1024 × 1024) and SHA-256. This does not change the container
version or add a required feature. The image is advisory; the Editor ignores its
pixels and malformed preview metadata when opening authoring content. Shell
readers validate it independently through `zipzi-project-preview`.
Stored PNG entries use complete SHA-256 names; JSON uses Deflate. ZIP admission
checks central-directory limits before indexing, validates ZIP64, local headers,
data descriptors and non-overlapping regions. Unsupported entries and required
features fail explicitly. Missing or corrupt images produce repair diagnostics;
they cannot silently become missing content during save.

The host supplies a private working directory and can share disk and image
memory budgets. ResourceView keeps captured immutable image versions alive
independently of the importer or Session. Staging is bounded, streamed, finalized,
synchronized and revalidated before publication. Replacement requires a captured
full-file fingerprint. Publication followed by directory-sync failure returns a
published receipt with a durability warning.

I/O reclaims abandoned working sets and destination staging files using owner
metadata and locks. Cleanup skips live owners and unrecognized files; failures
are logged without changing publication results. Readers admit ZIP indexes,
expanded JSON/codec workspace and PNG decode against the supplied memory budget.
ProjectSaveProgress reports preparation, actual uncompressed payload bytes,
finalization and publication independently of cancellation results.

Document JSON admission uses structural allowances in
`src/archive/decode_workspace.rs`. They cover input, parser/serde temporary
storage and decoded records. Before loading images, the reader releases decoder
scratch and reserves three times retained model storage plus 16 KiB for fixed
roots, indexes and validation scratch. Native model storage includes the function
data and stage graph held separately until freeze. The coefficients are
calibrated estimates, not an allocator-enforced hard memory limit.
`cargo test --locked -p zipzi-project --lib archive::decode_workspace -- --nocapture`
reports estimates and measured requested-byte peaks for numeric arrays, escaped
strings, metadata, geometry, keyforms, motions and rejected documents. Cases
include both sides of Vec capacity growth boundaries. The test-only allocator
forwards to System and isolates measurements by thread; its conservative realloc
peak includes both old and new buffers. It excludes allocator overhead, RSS,
stacks and other threads. Re-run this gate when codec or serde layouts change.

Native load and save project resource keys into archive entries at the file boundary.

## Image sequences

In memory each Mesh owns its optional image sequence. The native format since v54 stores
`sequence` on the Mesh record for a standalone Mesh. For a slotted Mesh it
continues to store the table on the corresponding Slot member, including
when reading historical projects with members. A slotted Mesh record cannot
also carry a table. Static meshes omit the field. The project codec maps
between the two locations when opening and saving.

A table has a zero-based `setup` and nonempty `frames`. Each frame references
an image asset and has UVs and optional local positions in Mesh vertex order.
Sequence tracks use the source Mesh ID, including for linked members. An
independent sequence needs no skeleton, slot, skin or slider.

## Import artwork

`ProjectImporter` imports of model3/MOC3 and Spine normalize packed
texture pages into independent image assets for each Mesh. Spine sequence frames
are cropped with their own UVs, and the setup frame reuses the Mesh image.
Runtime texture slots are treated as atlas pages.

Extraction copies source texels in the Mesh's UV triangles, including the linear
sampler's edge footprint, and clears unrelated artwork inside the rectangular
crop. Integer cropping and UV rebasing preserve sampling for rotated or sheared
regions without baking or changing positions, vertex IDs, faces, masks or keyforms.
Missing/corrupt runtime pages retain their existing resource diagnostics.

Extracted images are bounded, owned resource values until saved or exported.
Import performs no Session mutation. Runtime package and grouped transfer
outputs retain overwrite protection for the original input paths. Low-level
format decoders retain source UVs and pages for inspection.
Opening an existing Zipzi project does not repeat import normalization. Extraction
recovers the pixels available to the imported mesh, not missing original PSD art.

TransferSnapshot and export plans capture frozen state and ResourceView.
Transfer publication protects supplied project/import source paths; path aliases
use the same filesystem rules as publication. SDK/Runtime task wiring belongs to
the host migration stage.

Native projects use ordinary `.zipzi` ZIP files. Directory projects and bare JSON
are not user entrypoints. JSON encoding is private to the native archive boundary;
the experimental directory and CBOR codecs have been removed.

The native codec retains optional Warp and Bone original-shape snapshots,
their canvas coordinates, capture source, automatic-update policy and first-key
marker. Missing records remain missing when older projects are opened. Copies
and undo retain these records.

Motion initial keys and segment endpoints carry persistent UUIDs; Bezier
controls remain anonymous points. Auto Smooth compiles to numeric Bezier controls;
Frame Step lowers to Step spans using the same represented frame grid and sampler
as preview. Source-range crops include the extra playback frame on looping clips.
A tail change outside the motion3 endpoint tolerance that cannot be encoded returns
`MOTION_LOOP_TAIL_UNREPRESENTABLE`. `preflight_motion3` / `preflight_motion_exports` bound segment growth
and workspace before compilation. `export_motion3_with_summary` returns the
actual lowering counts; package reports and publication notices expose them.
Exports leave native authoring modes, preset sources and N intact. Reimported
motion3 contains ordinary numeric curves. A track with `before_first = inactive`
and a first key after time zero would lose its missing contribution on reimport.
Both preflight and publication reject it with `MOTION_ACTIVATION_NOT_REPRESENTABLE`.
Activation policy stays outside the original motion3 content fingerprint.

Key IDs are excluded from motion3 arrays and
opaque-content fingerprints; reimporting a motion allocates fresh key identities.

## Bounded observation resources

`read_project_texture_bounded` checks file length, fixed PNG header dimensions,
encoded/workspace limits and declared SHA256 before returning verified pixels.
Reads remain bounded if the file grows; truncation, corruption and content changes
fail explicitly. Cancellation is checked between read/hash chunks and after decode.
`PreparedImageContent::verified_texture` validates memory metadata and shares the
existing immutable pixel Arc without populating its PNG cache. Memory identities
use domain-tagged straight RGBA8 hashes with dimensions; file identities use the
verified PNG hash. Estimates do not verify external resource contents.

Focused checks: `cargo test --locked -p zipzi-project --lib texture::tests` and
`cargo test --locked -p zipzi-project --lib resource_budget`.

### Bone motion space (v54)

An optional `bone.motion_space.neutral` stores six finite f64 components
(origin XY, X axis XY, Y axis XY) of a nonsingular parent frame.
Absent means normal inheritance. Only a non-root chain with normal inheritance
and no nested boundaries can opt in. Simulation, slots and rigid attachments
keep their live matrices. Each weighted influence uses its own recomposed
matrix, including when a vertex spans two chains. Reflections keep their sign.

### Bone surface anchors (v54)

A root bone can carry an optional `surface_anchor` with a typed `source`,
a finite f32 pair (`point`) and a boolean (`orient`). A Warp source uses UV
coordinates. A Bone source uses local XY. The source chain must be independent
of the anchored bone, skinning and solver results. A separate read-only path
evaluates setup and ordinary parameters without motion or BlendShape deltas.
The point's displacement relative
to setup is added to the root. Optional rotation follows the change in local
horizontal tangent direction. A collapsed tangent contributes no angle.
No sampled positions, velocities or physics history are stored.
