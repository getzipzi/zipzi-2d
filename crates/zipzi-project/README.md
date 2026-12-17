# zipzi-project

Project persistence, asset management, and import and publication of model and animation resources.

The `resource_store` module prepares immutable image versions independently
of any document/session. `ResourceView` retains those versions and checks the new
Core `DocumentState` image references before snapshot pairing. Files are captured
into owned, budgeted image content; retaining an external path is insufficient.
Views survive their originating store. The final pixel or resource holder controls
reclamation. `ProjectIo` is the native SDK load/save entrypoint: load returns
DocumentState, ResourceView, project metadata and diagnostics; save accepts frozen
state/resources and returns an atomic-publication receipt. It owns no live model,
transaction or history. Resource keys are projected to archive paths without
rewriting model content. Missing images become explicit unresolved asset records
and retain their source description when saved again.

`ProjectImporter` returns `ImportedProject` values containing frozen state,
owned resources and protected input paths. The Spine adapter loads image resources for `zipzi-spine` and packages its native rig and clips. Model3/MOC3, CMO3/CAN3, PSD and
sidecar adapters use Builder and frozen projections. `TransferFormat::Psd` publishes
a layered raster snapshot of the default parameter pose from captured resources,
using the document export bounds and atomic file replacement. Project no longer contains
DocumentSession or DocumentStore; the caller decides when to publish an import.

File imports and SDK drafts share Spine atlas page conversion and region
resolution. A Draft reuses one converted image asset per premultiplied source
resource and retains the original for meshes that already use it.

Model3 import keeps diagnostics for sidecar IDs absent from the MOC. A loaded
sidecar with a virtual parameter or Part ID counts as a complete resource.
Runtime packages preserve those IDs in expression and motion tracks and in CDI
Part labels. Physics outputs imported with an empty destination stay editable
in native projects. Runtime export lists their native IDs in
`unassigned_physics_outputs` in the report and emits the assigned channels.

Focused checks:

```sh
cargo test --locked -p zipzi-project --lib
cargo test --locked -p zipzi-project --test authoring_formats
cargo test --locked -p zipzi-project --test cdi_tests --test expression_tests --test motion_tests --test pose_tests --test physics_tests
cargo test --locked -p zipzi-project --test cmo3_tests --test cubism_tests
```

Sidecar tests exercise native ZIP save/reopen, stable identities, reference
validation, opaque metadata and failed package imports. Cubism tests cover
captured resources, native-project equivalence and grouped output replacement.
The optional `--test mao_cubism -- --nocapture` gate uses the local licensed Mao
sample; it reports a skip when the model is absent.

The legacy `project_tests` and `sequence_tests` targets remain stage-five migration
inputs; the focused gates above do not establish a full Project regression pass.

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
`zipzi-project` and document versions 22 through 39, 41 through 48, and 53 through 61.
The v25–37 exception for legacy skeletal attachments still applies.
Opening a historical document leaves the file unchanged. Save and Save As
atomically write v61. Scalar operations and named outputs are available
immediately in memory. Save Upgrade Copy requires an unused path and
preserves the original. Use the original file with
older builds. The v53–v56 readers reject scalar operations even in unused
definitions. Versions before v58 also reject scalar grids. A grid owns its
axes, sample identities and cell values. It retains its output unit across saves.

v59 adds per-binding multiplication of interpolated BlendShape constraints.
Missing mix fields retain the historical minimum. v60 allows character outputs
to drive supported constraint channels below their animation tracks. v61 stores
optional breath presets and automatic blink timings.

The [v53–v61 codec](src/codec/functions.rs) stores definitions and instances in
`function_graph`. The character exposes controls as inputs. Motion instances
connect clocks to curves and timelines. The scene holds static geometry,
materials, rig and constraints. The library preserves unused definitions
and references shared by multiple calls. In v54 a call argument can be a
parent input, a typed constant, or the output of another local call.
The required `function_catalog` holds names and output targets for reusable
composites. v53 keeps its input-only wire contract. The legacy reader has a fixed upper
bound of v48. The [v48 writer](tests/support/v48/encode.rs) only builds test
inputs for migration tests.

In v55 a character application can contribute to a public control. Its
optional `control` field carries a blend mode and a typed weight argument.
A Slider constraint references its own instance. Its root calls the motion
definition and lists the applications used at that position in solver order.
The reader verifies the complete binding before projecting the motion ID
for rig authoring. Derived values and evaluation order are never serialized.

The [v56 stage codec](src/codec/functions/stages.rs) stores expression
contributions, physics rigs, Pose groups, effect and preview mappings, and
skeletal solvers in the function graph. Registrations refer to stage roots.
Shared rigs keep local driver, node and output identities. Activations,
particles and solver history live in playback sessions. The reader checks
that the recovered bindings reproduce the stored graph before publication.
`ProjectIo::for_upgrade_copy` requires a new destination. See the
[upgrade and rollback exercise](../../fixtures/function_v3/README.md)
for the two reader-compatible builds.

Opening v22 converts its four
motion segment kinds in memory, preserving key IDs, explicit Bezier controls,
and imported motion3 provenance. Frame stepping defaults to Off.
MotionSync references and captured settings files survive native save and runtime package publication. New Spine imports store the two Bézier controls for each curved
channel interval and derive the nine playback samples from those controls.
Existing sampled curves retain their ordered points through save and reopen.
The v22–v38 reader handles grouped Mesh `properties` and `animation_assets`.
The v39–v48 reader handles the flattened layouts, including typed BlendShape
`keyforms`. The v61 writer stores these samples in the corresponding functions.

Document v44 persists independent sibling order for the Part, Deformer and Bone trees.
Part and Deformer order can include Bones interleaved with scene objects.
Bone Tree order is stored in `hierarchy_order.skeleton` and leaves Slot draw priorities intact.

Document v43 supports Slot visibility and locks in `editor_state.objects`.
It stores all motion tracks in one `tracks` array. Each record has a
`kind` and a stable `id`. Target-keyed records carry the target ID directly.
Curves retain their relative execution order. `track_order` retains the explicit
display order of ordinary curves. The optional clip-level `binding_name`
preserves named skeletal bindings even for empty motions. Expression source
scenes use the same layout. Older documents retain their authored track and key
IDs, interpolation, event order and opaque-source fingerprints when resaved.

A Mesh can use a Bone as its geometry parent.
A Slot stores switchable Mesh references and control shapes in its `members` array.
Skin entries resolve a Slot and placeholder to the geometry's `target_id`.
Projects with legacy skeletal attachment records (v25–v37) are rejected on open.
Imported packed deforms and native Mesh edits retain
their individual tracks when they target the same Mesh.

Slots store their numeric setup draw order. Stepped keys store priorities by Slot ID in
`values` and by independent Mesh ID in `mesh_values` (v42). Each key replaces both
override maps. A Mesh with no override uses its ordinary evaluated priority.
For a merged weighted Mesh, `hierarchy_order.mesh_bone_owners` records its Bone
in the tree while its geometry stays in model space. Opening v36 or earlier converts setup indices and keyed
permutations to the same priorities. Mesh and Transform records
use the same optional `geometry_parent`. Its value is `{"kind":"transform","id":"…"}`
or `{"kind":"bone","id":"…"}`. Model-space geometry omits the field.
Opening v22–v35 reads the historical Mesh `deformer_id` and Transform `parent_id`.
Meshes and control shapes own their skinning bindings. Native Mesh keys address each bone influence
by its stable ID. v32 introduced Mesh-local deform keys addressed by vertex ID.
v31 introduced ordinary parameter grids for bone-local poses.
v30 stores stable IDs for every skeletal timeline and key,
including draw order, sequences, deforms, and physics resets. Older documents
receive missing IDs on open. v28 introduced skeletal tracks and event payloads
in the owning motion. Versions 25 through 27 migrate skeletal clips from the
rig in the Project decoder before Core validates the current document records.
Events with a unique time/name match keep the ordinary key ID and acquire the
skeletal payload. Ambiguous occurrences retain their original delivery paths
and order. Load diagnostics identify the affected motion.
Mesh and Warp parents retain the Transform or Bone identity encoded on disk.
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
storage and decoded records; freezing reserves three times retained model storage
plus 16 KiB for fixed roots/indexes and validation scratch. The coefficients are
calibrated estimates, not an allocator-enforced hard memory limit.
`cargo test --locked -p zipzi-project --lib archive::decode_workspace -- --nocapture`
reports estimates and measured requested-byte peaks for numeric arrays, escaped
strings, metadata, geometry, keyforms, motions and rejected documents. Cases
include both sides of Vec capacity growth boundaries. The test-only allocator
forwards to System and isolates measurements by thread; its conservative realloc
peak includes both old and new buffers. It excludes allocator overhead, RSS,
stacks and other threads. Re-run this gate when codec or serde layouts change.

Native load and save project resource keys into archive entries at the file boundary.

## Import artwork

`ProjectImporter` imports of model3/MOC3, CMO3/CAN3, and Spine normalize packed
texture pages into independent image assets for each Mesh. Spine sequence frames
are cropped with their own UVs, and the setup frame reuses the Mesh image.
Runtime texture slots are
treated as atlas pages; editable Cubism imports identify active atlas inputs and
shared pages, keeping independent original artwork intact.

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

The native codec retains optional Warp/Rotation original-shape snapshots,
their canvas coordinates, capture source, automatic-update policy and first-key
marker. Missing records remain missing when older projects are opened. Copies
and undo retain these records; exchange formats such as CMO3 report their loss.

Motion initial keys and segment endpoints carry persistent UUIDs; Bezier
controls remain anonymous points. Auto Smooth compiles to numeric Bezier controls;
Frame Step lowers to Step spans using the same represented frame grid and sampler
as preview. Source-range crops include the extra playback frame on looping clips.
A tail change outside the motion3 endpoint tolerance that cannot be encoded returns
`MOTION_LOOP_TAIL_UNREPRESENTABLE`. `preflight_motion3` / `preflight_motion_exports` bound segment growth
and workspace before compilation. `export_motion3_with_summary` returns the
actual lowering counts; package reports and publication notices expose them.
Exports leave native authoring modes, preset sources and N intact. Reimported
motion3 contains ordinary numeric curves. CAN3 preserves aligned, shared Frame
Step schedules as native N; independent intervals become editable Step keys,
with unstepped curves retained. Fractional origins use scene-FPS sampling with
conversion diagnostics. Frame Step does not require the optional animation
resampling flag.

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
