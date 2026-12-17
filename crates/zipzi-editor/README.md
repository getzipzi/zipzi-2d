# zipzi-editor

The Zipzi 2D desktop editor provides modeling and animation workspaces and hosts
Runtime sessions for the [Python SDK](../zipzi-python/README.md). It is built
with GPUI Kit and uses [`zipzi-editor-core`](../zipzi-editor-core/README.md) for
editing state and [`zipzi-editor-render`](../zipzi-editor-render/README.md) for
rendering.

## Develop and test

Run commands from the repository root. The workspace requires Rust 1.100.1 or
newer, uv 0.10.7 or newer, and CPython 3.14. See the
[root README](../../README.md#development) for workspace setup.

- **macOS:** Xcode Command Line Tools and a Metal-capable GPU are required.
  Model previews use Metal by default; wgpu is available as an optional backend.
- **Windows:** MSVC C++ Build Tools, the Windows SDK and a usable GPU are required. Model previews use native D3D11 on GPUI's device.
  Build with `--features wgpu-backend` to compare with the wgpu/DX12 preview.

macOS and Windows Modeling viewports check the preview mailbox immediately
before building their content. A ready frame supplies both the model image and
its matching editing overlay, without waiting for the worker or GPU. This avoids
delaying a result until the next UI frame when its normal callback is waiting
behind the current draw. Async delivery remains active for later results and
animation; existing binding/version checks reject obsolete frames. Set
`ZIPZI_PREVIEW_LATCH=0` to compare the previous callback-only delivery path.
Rendering stays on the preview worker.

The optional macOS Modeling canvas scheduling experiment is independent of
the mailbox. Launch with `GPUI_METAL_FRAME_PACING=1` to try it. Unset it or
use `0` to keep immediate dispatch. Compare input latency, visible input age
and new preview FPS alongside GPU timings using the
[window benchmark](../../tools/benchmarks/README.md#canvas-frame-pacing).

Ordinary Mesh vertex drags apply every move to the Core candidate. The first
changed candidate requests a preview immediately. Subsequent changes share one
pending scene request for the latest candidate. Release settles that request
synchronously, and cancellation rolls back the edit.

Parameter tracks and linked two-axis Pads use LeadingLatest. The thumb and
number show the current target while the last applied pose can still be visible
on the canvas. A Pad applies both axes with one setter. Release applies the
final pointer position synchronously. SlideNumber and text input apply
immediately.

Playhead scrubbing applies mouse moves and edge scrolling immediately through
the same ruler mapping. Press pauses and locates the playhead, and release
locates it synchronously using its own position. See the
[dense-input plan](../../docs/plans/dense-input-scheduling.md) for the experiments
behind these choices.

Start the editor with Cargo on either platform:

```sh
cargo run --locked -p zipzi-editor
```

For a development build and process management, use the cross-platform launcher:

```sh
uv run --locked python tools/dev.py editor run
uv run --locked python tools/dev.py editor watch
uv run --locked python tools/dev.py editor reload
uv run --locked python tools/dev.py editor stop
```

`editor watch` uses `watchexec` native file notifications on macOS and Windows
to rebuild and relaunch on source changes. Install it with
`cargo install --locked watchexec-cli` (or `brew install watchexec` on macOS).
Edits during a build queue another reload; a failed build preserves the running
Editor. Closing the Editor also stops the watcher. `./tools/dev-editor.sh` is
available as a shell wrapper. The launcher keeps build and process files under
the checkout's `target/` directory by default. On Windows, reload and stop
request a safe exit and preserve the running editor if it has unsaved documents
or connected clients.

Choose a focused test for the change:

```sh
# Editor core logic
cargo test --locked -p zipzi-sdk --lib adaptive_mesh::

# Editor UI logic
./tools/test-editor.sh ui mesh_generation::

# Python client connected to an installed editor host
./tools/test-sdk.sh python-connected --editor-host /absolute/path/to/zipzi-editor
```

On Windows, use `uv run --locked python tools/dev.py test editor` or
`uv run --locked python tools/dev.py test sdk` with the same modes and filters. Editor shell gates clear
`ZIPZI_DEV_SESSION_DIR`; unset it explicitly for direct Editor Cargo tests so
they do not attach to a live development session. Native Metal acceptance and
screenshot tests require macOS and Metal; Windows UI logic tests are available.
See [test coverage and prerequisites](../../tools/README.md#test-coverage) and
`./tools/test-editor.sh --help` for the available gates. Full and acceptance
runs are more expensive than focused tests.

## Function Editor

The [Workbench](../../docs/archive/plans/function-editor-ui.md) opens at the bottom of
the editor. The title bar shows **Setup** and the current editing target.
Click the target to resume it. The global preview control switches a motion
between editing and a read-only result. The viewport header groups display
and navigation controls in the sliders menu on narrow panels.

Use **Open** in the tab strip or open **Assets**. Search assets by name,
category or usage. A single click inspects an item. Double-click it or use
the open button to make it the editing target. Selecting a preview expression
in the animation library still changes the activation schedule.

- **Motions.** Playback and editing controls are below the tabs. More contains
  frame stepping, ruler units and controls that do not fit at the current width.
  Use Add to search for an unkeyed parameter or object property and insert
  its first key at the current frame. The same menu offers existing motions
  and reusable definitions. Type or drag
  the sampling frame in the caller. With a call selected, K focuses its sample.
  In Happy at frame 48, changing Blink from frame 10 to 5 edits this mapping.
  Follow the arrow to edit Blink itself. Changes there affect every shared use.
  The context bar can show the parent pose, return to the sampled frame and
  return to the caller. The parent pose is read-only.
- **Parameters.** The inspector contains the drivers, blend modes, weights,
  order and ports. A control can overwrite, add or multiply according to the
  units of its source. Under Add, choose a target parameter and either a
  preset mapping or Custom. For a custom mapping, edit both endpoints and the
  weight. The proposed before and after values come from the pending edit.
  Apply publishes the mapping in one history step. In linked preview, the input and effective values are
  distinct. In shape editing, the grid and canvas use the isolated coordinate.
  With EyeOpen at 0.50 and a linked result of 0.30, keying at 0.50 writes the
  shape at 0.50. Keying an existing cell selects it. Adding a coordinate to a
  multidimensional grid shows the resulting size before expansion.
  A linked parameter can take its application weight from another parameter,
  a local Weight output or a two-axis table. On a blend shape binding, choose
  Minimum or Multiply to combine the ordered constraint coefficients.
  Constraint inputs support manual Slider time, Slider and IK mix, and
  skeletal physics wind and mix. An animation track takes precedence.
  Add breath targets here and edit their shared period, amplitude, center
  and phase. Eye blink members also expose the four timing settings.
  Both presets run in interactive preview.
- **Reusable functions.** Open a parameter function, use Add input to append a named axis,
  then choose an output unit and operation from Add operation. Every caller
  gets an explicit initial argument. In the inspector, each operand accepts
  a fixed value, a compatible input or a local output. The output menu
  renames the label, keeps a result internal or exposes it again.
  In the parameter inspector, assign multiple outputs of one call, review
  the resulting parameter values, then apply or cancel the batch. Drag
  a fixed Weight argument to preview all contributions before release.
  Saving writes v53. Choose Save a Copy to keep an older project intact.
- **Expressions.** Open the expression itself to filter entries, edit values
  or choose a blend mode. The curve button opens a separate activation axis.
  Times there are measured in seconds from activation. Editing the initial
  value preserves later keys. There is no need to seek the motion to frame zero.
- **Connections.** Switch to Connections to follow a local path. A node selects
  its associated object. An arrow enters an available source. Use Back to
  restore the previous view. In a reusable definition, drag an input or output
  to the circle beside an operand, or open its source menu and use the arrow
  keys and Enter. Review the replacement before applying it. The pencil
  disconnects the driver and asks for a fixed value. Extract a branch with
  its dependencies or all pure calls. Review the proposed inputs, outputs
  and direct callers, apply, then use Insert function to reuse the definition.
  Look under More for Connections on very narrow panels.
  Expand branches to see more outputs. In Relations,
  pin a selection and search direct references and indirect influences while
  continuing to edit curves.
- **Result inspection.** Select a mesh in result preview and use Trace frame.
  Properties and Connections share a snapshot of the displayed request.
  Activation, physics substep and frame-end values are labeled separately.
  Refresh an older trace before following it. After editing a source, return
  to the same motion position to compare the new result.

[FunctionEditor](src/panels/timeline/view.rs) renders the active
[FunctionProjection](../zipzi-editor-core/src/timeline/editor.rs).
Each input keeps its own zoom, scroll position, search and key selection.
The dock uses `FunctionEditor` in saved layouts.
Use [curve_track](src/panels/timeline/function_curve.rs) for local scalar
curves and call arguments. Only show a nested curve against the current ruler
when each call forwards that input directly.

Use H to pan in either mode. Function brush selection operates on the
displayed mesh vertices. Use Shift to add and Alt to remove, then switch
to Select to move the selected group.

Pause an editable motion and select a mesh with an independent source image.
The pencil on the left toolbar opens Setup mesh editing with the displayed
pose as a fixed reference outline. The outline follows the camera and cannot
be selected. Mesh operations use Setup coordinates and normal topology checks.
Click the motion name in the title bar to return to the paused motion. With the weight
tool active, the corresponding action paints base weights on the posed mesh.

Open **… → Layout** at the top right to see or change the active layout.
**Default Layout** groups Bone Tree, Deformers, Parts Tree and Draw Order on
the left alongside Assets. On the right, Properties and Relations share the upper group, with
Parameters and Constraints below. The Workbench stays at the bottom.
**Modeling Layout** keeps the former Modeling arrangement. Switching documents
keeps the window layout and restores each document’s editing target.

Use **Save Layout As…** to make an independent copy of the current dock tree
and timeline column width. Changes to the active layout are saved automatically.
Select a named copy to rename or delete it. **Restore Default Layout…** resets
only the default arrangement.

The first launch uses the saved Animation layout regardless of the previous
mode preference. Later launches restore the selection in `layouts.json`.
The built-ins use `layout-function-animation.json` and
`layout-function-modeling.json`. Missing built-in layouts start with their
preset. Named copies use `layout-<uuid>.json`.

Shortcut overrides in `keybindings.json` use the command names in the
[command catalog](../zipzi-editor-core/src/commands/catalog.rs). Use
`panel.assets` for Assets, `panel.motions` for Motions and
`panel.function-editor` for the Function Editor. An unknown command rejects
the overrides file and loads the last valid bindings or the defaults.

```sh
uv run --locked python tools/dev.py editor run
./tools/test-editor.sh fast function_v2::
./tools/test-editor.sh fast viewport_targets::function_editor
./tools/test-editor.sh ui function_editor
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=function-v3 ZIPZI_SCREENSHOT_DIR="$PWD/target/function-stages" cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=function-v2.6 ZIPZI_SCREENSHOT_DIR="$PWD/target/function-editor" cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
```

The screenshot test needs macOS and Metal. Run
`./tools/test-editor.sh ui workspaces::` to exercise layout migration, window restoration and both
presets. The `function_editor_requires_setup_before_weight_strokes` UI test
checks the Idle frame 30 workflow, including cancellation, save and Undo.

## Animation interval curves

Select starting keyframes in the Dope Sheet or Curves view, or click a curve
segment. Click the arrow beside the Curve view toggle to edit interpolation to
the following key. Choose Linear, Auto Smooth, Bezier, Step or Inverse Step.
Bezier exposes 25 easing presets with shape previews. A `≈` marks an
approximation of the named function. Imported and manually edited controls
display Custom. Toggle Align for aligned editing or choose Tidy to restore
straight thirds.

Frame Step samples and holds each interval every N frames at the motion FPS.
Off / N=1 evaluates continuously. Choose two or three frames from the popover,
or choose Custom to enter a positive integer N. Step and Inverse Step retain N for later
type changes. Inserting a key restarts the interval's grid. Fades, mixing and
physics can continue changing the full-effects image; Motion only previews raw
channel values. Events retain their real timestamps.

Properties uses the same Interval curve state and provides exact handle fields.
Mixed selections preserve every field the user has not changed. Terminal keys
are excluded from the displayed interval count. Locked/read-only intervals and
event selections disable editing with a reason. In narrow panels, More tools
lists Curve view and Interval Curve Settings together. Number drags preview a
Draft. Release commits one undo step, and Escape restores the baseline.

Native `.zipzi` preserves editing modes, presets and N. Runtime motion3 export
bakes the effect with a bounded preflight and reports its segment counts.
Reimported motion3 contains ordinary Bezier/Step segments. CAN3 preserves shared
Frame Step schedules as native N and converts independent interval settings to
editable Step keys. Fractional origins use scene-FPS sampling with diagnostics.

Native curve entrypoint and focus screenshots:

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=curve-authoring cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
```

## Native project files

Open and save `.zipzi` files from the File menu. A project is one ZIP archive
containing the document and every valid image resource; copying the file carries
those resources with it. The Editor manages private resources under the platform
cache directory (`ZIPZI_CACHE_DIR` overrides it). Directory projects and bare JSON
are no longer supported as user project inputs.

Launch with one or more files; use `--` before filenames beginning with `-`:

```sh
cargo run --locked -p zipzi-editor -- -- "角色 one.zipzi" "角色 two.zipzi"
```

Startup, system file events and the Open dialog share a bounded queue (128 files,
1 MiB of paths). An existing Editor receives requests through its private Runtime
endpoint, including when it has no window. Opening the same file activates its
existing document; another path is a separate project even if its document UUID
matches. One failed file does not prevent the next file from opening.

Release macOS bundles register `.zipzi` as a regular ZIP document. Development
bundles offer support without claiming the default association. The Windows
portable archive includes `Register-FileAssociation.ps1` and instructions for
registering or unregistering the current application location for the current
user. Choose the default application through Windows settings; register again
after moving the portable application.

## Welcome panel

Starting without a project shows a dismissible panel inside the main window, with
New/Open actions, recent projects and the GitHub repository link. Opening a file
from the system skips the panel. Closing the last project leaves the empty
workspace visible. Escape or clicking outside dismisses the panel. Reopen it
from **Zipzi Editor > Welcome**.

## Resident application host

The application menu and About dialog provide **Check for Updates**. A quiet
title-bar icon appears only when an authenticated update is ready. Automatic
updates and explicit restarts respect unsaved projects, Runtime jobs and SDK
connections. See the [desktop update reference](../../docs/references/desktop-updates.md)
for release configuration, signing, packaging and installed upgrade acceptance.

Start the editor without a window using:

```sh
cargo run --locked -p zipzi-editor -- --no-window
```

Choose **Use an AI agent** on the welcome screen or in the application menu
to copy a prompt for the current Editor, copy either installation command,
or read the offline quickstart. The prompt targets Connected sessions.
Use Local for independent scripts that do not need a running Editor.

Run the Editor executable directly for read-only discovery without opening a
window or connecting to the resident host. Use its full path if it is not on
your PATH. On Windows, pipe output to `Out-String` in PowerShell.

```sh
zipzi-editor --help
zipzi-editor --sdk-info
zipzi-editor --sdk-info --json
zipzi-editor --sdk-docs
```

The JSON includes the Editor version, protocol, required Python range, and
matching package commands under `sdk.connected.install` and `sdk.local.install`.
Discovery works offline. Installation requires a package index with matching
releases or the corresponding wheels.

The Python SDK can connect to the resident host and share its Runtime sessions,
documents and history. When connected clients, pending jobs or an explicit
`--no-window` launch keep the host resident, closing a window detaches its view;
reopening a window attaches the resident sessions. **Close Project** resolves
unsaved changes and releases the project's Runtime session and history. Once
in-flight preview work completes, its unused GPU textures are released; shared
textures still used by open projects remain cached.
Otherwise, closing the last window exits after any unsaved
documents are resolved. Use Quit to explicitly exit. See the
[Python SDK guide](../zipzi-python/client/python/zipzi/docs/guide.md) for
connection and session usage.

The status bar shows why closing the window will leave the host running. On
Windows, the notification-area icon appears while the host has no window. Its
menu can reopen the Editor or use the normal Quit flow. Force Quit requires
confirmation, discards unsaved work and interrupts Runtime jobs and SDK connections.

While SDK clients are connected or jobs are outstanding, the host holds a
platform activity to prevent macOS App Nap throttling background requests. It
still allows normal system idle sleep. The activity is released once clients
disconnect and work completes; idle `--no-window` residency alone does not hold it.

## Local model acceptance

Some acceptance tests use separately obtained model assets under
[`models/local/`](../../models/README.md). Missing optional assets are reported
as skips. Set `ZIPZI_ANIMATION_REQUIRE_ASSET=1` or
`ZIPZI_TIMELINE_REQUIRE_ASSET=1` to require them.

The opt-in format round-trip test can be run on macOS with the local Mao asset:

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test acceptance transfer_roundtrip::mao_repeated -- --ignored --nocapture
```

## Native screenshots

On macOS, run a screenshot scene against the production application library:

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=timeline cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
```

Omit `ZIPZI_SCREENSHOT_SCENE` for the default set. Available scenes are defined
in [`acceptance/screenshots.rs`](acceptance/screenshots.rs). Screenshots go to
`target/headless-screenshots/` by default; `ZIPZI_SCREENSHOT_DIR` overrides the
output directory.

The `warp` scene captures inline subdivision inputs, Warp point editing and
Mesh transform frames in English, Simplified Chinese and Japanese. Set
`ZIPZI_SCREENSHOT_SAVE=1` to save every image from that scene.
The `warp-authoring` scene compares all four Bezier policies on a textured grid
and captures direct controller-density edits in those three languages.
The `warp-keep-children` scene exercises native Command dragging in all three
languages, checks that every textured child vertex stays fixed, and verifies that
the toolbar button and Properties checkbox are absent.
The `deformer-original` scene exercises recording, density changes, restore review,
Cancel and Apply, checks the restored Warp lattice and captures Warp/Rotation
record states in all three languages.
The `rotation` scene checks content-centered creation, direct picking of unselected bones, bone hover and drag
overlays, live modifier changes, angle readouts, uniform scaling and Alt/Option
display-length adjustment in all three languages. Set `ZIPZI_SCREENSHOT_SAVE=1`
to save all fifteen images.

Unselected Warp deformers show their evaluated outer lattice outline by default.
Click the outline to select the Warp; its interior remains available for Mesh picking.
Separate title-bar buttons hide unselected Warp outlines and Rotation bones in that
viewport independently, including direct picking. Selected editing controls remain available.
All/ancestor Warp grid commands add reference detail to these outlines.
Object and Warp transform frames share a 6 logical-pixel margin.
Primary editing points and handles render at 6 logical pixels; secondary Warp
lattice points render at 5 pixels. Both use a circular 6-pixel hit radius. Editable lines use a 3-pixel hit tolerance. Rotation surfaces
use the exact bone polygon; unselected bones render at 20% opacity.
Picking gives selected objects priority when their geometry is hit. With equal
selection priority, points rank before lines and surfaces, and the nearest point
or line wins within its class. Mesh surfaces retain their compositing order
within each selection tier. Hover changes color without growing hitboxes.
Reference lines use 0.5-pixel strokes and active lines use 1-pixel strokes.

## Deformer creation

New Warp and New Rotation wrap the current selection in one undo step. Toolbar,
menu and shortcut creation share this behavior; row menus prioritize a nonempty
selection over the clicked row. Selected Parts include their organization
descendants. Selected parents retain their children, and organization ownership
and drawing order stay unchanged. Base shapes, parameter keyforms and BlendShape
deltas are converted together to preserve the evaluated result. Without a
deformable selection, creation produces an empty deformer.

New Rotation places its origin at the current evaluated content center, including
nested Mesh descendants, and converts all child shape channels together so the
artwork stays in place. Empty UI creation uses the last active Modeling viewport
center, including after leaving that viewport to activate a toolbar or menu.

Selected deformation roots must share a parent. Inserting a Rotation below a Warp
requires a static axis-aligned affine Warp space; other Warp spaces reject the
whole operation. New Warp supports animated, nonlinear parent Warp lattices.

Mesh moves between parents in the Deformer tree preserve base positions,
ordinary parameter keyforms and BlendShape displacements. Static rectangular
Warp lattices and Rotation chains support this conversion, including nested
Warp/Rotation parents. Unsupported nonlinear, driven or singular parent spaces
reject the whole move instead of applying model coordinates as Warp coordinates.
Sibling reordering does not convert geometry. Hover only checks support; release
builds the numeric conversion and commits it with the hierarchy in one undo step.
Whole Rotation subtrees can change parent while keeping child geometry in place.
The Rotation's origin, reference angle and inherited scale are compensated,
including ordinary keyforms and BlendShape translations/scales; child Mesh and
nested deformer data remain intact. Angle channels stay unchanged, including
BlendShape angle clamping. Mixed selections normalize selected descendants and
commit in one undo step. Warp subtree roots, singular parents and conversions
that would change BlendShape scale clamping remain unsupported. Ordinary Rotation subtree dragging
captures the current modeling pose, including driven Rotation ancestors, then
inherits the new parent's subsequent motion. A plan expires if preview inputs
change before publication. The explicit preservation review retains its
full-domain option, which requires fixed ancestor frames over that domain.
Reordering deformers under the same parent remains available.

## Object display colors

In Modeling, use **Properties → Display** to color Parts, ArtMeshes, deformers,
and skeletal objects. The color follows the project and appears in the hierarchy
and on supported viewport controls. A parameter group's display color fills its
header row in the Parameters panel. Use the reset button to follow the defaults
in **Settings → Default object colors**. Multiply, screen, and Slot tint controls
continue to edit the rendered model.

## Part compositing

Select a Part and enable **Offscreen drawing** in Properties to composite its
contents as a group. The Part's layer icon indicates compositing; Offscreen is
an internal component rather than a separate row or creation-menu item.
Properties exposes opacity, multiply/screen colors, blend modes and clipping
masks. Use the Part's existing visibility controls to hide its contents.
The Part's Enabled checkbox reflects both its own flag and its Offscreen flag;
enabling it restores a disabled composite without replacing its settings or
keyforms, in one undo step.
Removing compositing preserves the Part and its
contents; Undo restores its settings and animation data.

Opacity and colors edit the current stored Part keyform, or the static appearance
when the Part has no parameter binding. Interpolated poses and contributing
Offscreen BlendShapes require returning to an editable stored/base shape. Shared
source keyforms are detached for the edited Part slot, preserving other samples.
Numeric/color previews support cancellation and commit as one undo step.

`ZIPZI_SCREENSHOT_SCENE=part-offscreen` captures the Chinese Part inspector with
offscreen drawing enabled and opacity set to 60%, using the native Metal harness.

## Deformer properties

Select one Warp or Rotation to edit its local appearance and organization in
Properties. Parent choices use the same shape-preserving move plan as the
Deformer tree; unsupported conversions explain their refusal. Rotation origin
inputs use parent coordinates and retain f64 precision. Angles are in degrees,
scale is a percentage, and the reference angle edits the definition separately
from the current pose. Stored ordinary keyforms receive pose/appearance changes;
interpolated poses and contributing Deformer BlendShapes require returning to an
editable stored/base shape. Multiple selections currently request a single target.

Mesh and Deformer use the same basic field configuration and flat property-row
layout: name, runtime ID, Part, parent deformer, opacity, multiply/screen colors
and enabled state. Mesh-specific fields are inserted in their existing positions.
The shared color controls include white/black reset buttons. Deformer keeps its
own parent-move validation, shape destination and extended opacity range.

Warp subdivisions or Rotation pose follow those basic fields. Grid and Bezier
density for a new Warp defaults to 5 × 5 grid cells (36 points) and 2 × 2 Bezier
cells (9 anchors). Nested grouping preserves a parent lattice when needed to keep
the existing deformation. Density can be edited directly with horizontal × vertical inputs: Enter
or blur commits, Escape cancels, and dragging a number previews one undoable
edit. Grid density resamples all related shapes; Bezier density refits stored
controllers while preserving grid positions. Interpolation has no editor choice;
the stored runtime mode remains available to importers/SDK code. Bezier controls
and original-shape recovery remain collapsible.

Mesh, Warp, Part and Offscreen selections have canvas transform frames.
Rotation uses a Spine-style bone: drag its circular root to translate, its body
to rotate, and its square tip to scale uniformly along the bone axis. Hold
Alt/Option when pressing the tip to adjust the display length without changing
the pose or its children. The chosen tip operation stays fixed until release.
Initial display length follows a ray from the evaluated root along the displayed
bone direction to the combined descendant Mesh bounds, including hidden and nested
Meshes. The tip stays 15% inside the forward intersection segment. The length is
captured once and saved at a reference scale; missing/degenerate bounds or a ray
that misses the forward bounds fall back to 128 model units.
The Rotation Properties panel exposes Bone length as an Editor-only numeric field,
independent of pose and keyforms, with preview and undo/redo. Rotation values
truncate their display to two decimal places for origins, one for angles and bone
length, and three for scale percentages. Tiny nonzero values retain necessary
digits; shortened display text never quantizes stored values on focus or submit. Imported
coordinate conversion scales are normalized against that reference; subsequent
own/inherited scale changes and viewport zoom apply to the bone body,
including its width, without a minimum screen length. Root and tip handles keep
a fixed logical-pixel size and hit radius. Cubism imports
retain a 90-degree display-axis offset to match their vertical handle convention;
native bones keep their horizontal reference. This Editor metadata persists across
save/reopen and affects painting and picking without changing runtime poses. Bones use
a blue fill from the Warp transform-frame palette when selected, and a translucent
gray fill when unselected. Unselected bones remain
visible and directly pickable independently of the optional Warp helpers; every
overlapping bone appears in the canvas candidates, respecting visibility, locks
and viewport isolation. Painting and picking share the same bone geometry.
Selected bones show numeric feedback while dragging.
Containers transform their drawable contents; selected deformation descendants
are normalized so a parent and child are not moved twice. With two or more
selected points the frame operates only on those points; zero or one uses the
whole object. Drag the four-way arrow outside the right edge to translate, square
handles to scale and the round handle to rotate. Frame
edges only display the bounds and never capture translation. Direct point drags
and keyboard nudges still operate on the selected points. Shift constrains
translation, preserves corner scaling proportions, and snaps rotation to
15-degree increments.
Alt/Option scales around the frame center. Shift+Alt/Option enables fine steps:
translation in one canvas-unit increments, rotation in one-degree increments,
and scale ratios in one-percentage-point increments relative to the press shape.
Fine translation retains axis locking; fine corner scaling is uniform and
centered. Object frames and Rotation controls share the same modifier policy for
translation axis locking, rotation steps and fine translation/scale increments.
The Rotation body supports continuous rotation across full turns. Rotation
scaling is always uniform; Alt/Option at tip press reserves the gesture for display length. Shift and Alt/Option take effect as they are pressed
or released during a drag, including with a stationary pointer. Shift locks the
dominant translation axis until released; pressing it again chooses a new axis.
Alt/Option changes the scale pivot immediately. Every preview recalculates from
the same press geometry and parent space, so toggling constraints does not
accumulate transforms or create additional undo steps.
Container transforms involving Rotation children scale uniformly; incompatible
parent spaces reject unrepresentable transforms.
Escape cancels a gesture; commit creates one undo step. Locked objects and
noneditable parameter poses retain their normal editing restrictions.

Hold Command on macOS or Ctrl on Windows before dragging Warp or Rotation
controls to keep child artwork fixed while translating, rotating or scaling the
deformer. Both use the same coordinate compensation, including ordinary keyforms
and BlendShape child channels. This policy stays fixed for the gesture while
Shift/Alt constraints remain live. The edited deformer and its ancestor spaces
must be static and reversible; unsupported conversions cancel the complete edit.

Arrow keys in a focused Modeling canvas move the current selection by one canvas
unit, Shift+arrows by ten and Alt/Option+arrows by 0.1. Text inputs, hierarchy
navigation, timelines, modal dialogs and topology-edit mode retain their keys.
Each key event commits one undo step and refreshes all affected viewports.

Warp shows division points and Bezier controls together, without a display-mode
switch. Thin gray lattice lines and small gray points sit below muted green
Bezier curves, larger green-bordered anchors and solid green tangent handles.
Coincident points pick the Bezier control first. Region selection can include
both types; mixed transforms move explicitly selected grid points once while
applying controller influence to the remaining grid. The canvas context menu
controls ancestor Warp grid visibility. Numeric transform dialogs and frame-configuration
menus have been removed. Frames follow their current targets automatically.

Fine-point edits retain the controller. By default, later Bezier edits add the
controller's change to the grid, retaining hand-edited detail. **Reset controller**
rebuilds controls without moving grid points; **Reform from handles** replaces
the current editable shape's grid with controller samples. **Auto reform on
edits** does that on subsequent Bezier edits; changing the toggle alone leaves
geometry unchanged. These settings and actions use ordinary undo/redo and native
project persistence.

Bezier influence offers selected controls, local cosine smoothing (two controller
cells), global Gaussian smoothing, and preservation of opposing tangent length
ratios. These are Zipzi policies, without a claim of Cubism equivalence. Smoothing
can affect controls outside the selection; the viewport status names the active
policy. Whole-Warp transforms keep their affine behavior and grid detail.

Holding **Command on macOS / Ctrl on Windows** at the start of a Warp drag keeps
children fixed for that gesture. There is no persistent mode, toolbar button or
Properties checkbox; subsequent ordinary drags deform the children normally.
The shared plan changes the Warp and compensates child base shapes, ordinary
keyforms and BlendShape deltas
in one undo step, including nested nonlinear Warp subtrees and Rotation children.
Cancel or dragging back to the start restores the captured data exactly.

The edited Warp must have reversible affine old and new maps and static ancestor
spaces. Current support admits rectangular Warp ancestors and Rotation chains;
driven or nonlinear edited/ancestor maps, density changes, locked dependencies
and conversions with measured preservation error above 0.01 canvas units reject
atomically. Validation checks actual float32 mapping and child-position errors;
absolute coordinate magnitudes do not consume the tolerance. Non-finite outputs
are rejected.
Local control edits that make the map nonlinear are rejected. Independent
interior/exterior samples and parameter endpoints/key midpoints supplement the
constant affine channel conversion; their measured maximum is not a global
error bound. There is no arbitrary nonlinear keep-children conversion yet.

**Original shape** shows the recorded source and provides **Update original**,
**Restore original** and automatic first-key updating for Warp and Rotation.
New deformers record their canvas shape at creation. The first ordinary keyform
can replace it once; deleting and recreating a binding does not repeat this.
Manual update disables automatic updating. Imported objects and older projects
without a record show that state and require an explicit update.

Update and Restore use the current editable base or ordinary keyform and the
frozen preview parent pose. Restore maps the saved canvas shape through the
current parent, retaining that parent's pose and the current Rotation reference
angle. A review dialog precedes shared conversion-grid/interpolation changes or
stored-controller density refits. Cancel changes nothing; Apply publishes one
undo step. Missing controllers remain derived using the current authoring settings.

Restore requires an invertible affine current parent space. Missing records,
type mismatches, active deformer BlendShapes, nonlinear/singular current parents,
locked dependencies and tolerance failures reject the operation atomically.
A controller captured under a nonlinear parent cannot be restored as equivalent
cubic curves; a baked Warp lattice without a stored controller can be restored.
Original records survive native save/reopen, copying and undo; CMO3 reports their
loss. These actions restore a shape rather than rolling back the document.

## Drawing order

In Modeling, select a mesh, slot or drawing group in the viewport, Parts tree,
Bone tree or Draw Order panel. Press `=` or `-` to change its drawing priority by
10. Hold Shift to change it by 100. Keypad plus and minus use the same steps.
Steps are relative to the current priority, so increasing 13 gives 23. For
example, to move an object from 300 in front of a neighbor at 400, press
`Shift+=` and then `=` to reach 410. A step that would exceed the editable
range is skipped.

Selecting a slot or any of its candidate meshes edits the shared slot priority
across skins. An independent mesh, including one created by merging a slot,
has its own priority. A drawing group moves as a unit within its parent.
Holding a key previews each change and releasing it creates one undo step.
Escape cancels the preview.

## Selecting objects and vertices

Modeling and paused Animation share the Select and Lasso tools. Selecting one
or more meshes shows their vertices. Drag a vertex directly, or select several
and drag any selected vertex to move the group. Clicking another object clears
the vertices and selects that object. Shift-click toggles membership and
Alt-click removes it. Use the viewport visibility controls to show or hide bones
and deformers.

With only meshes selected, a box, lasso or canvas Select All targets vertices
on those meshes. With an empty selection, Select All first selects visible,
unlocked objects of the last active kind (meshes by default). For example,
press Command+A twice on an empty mesh canvas to select all meshes and then
their vertices. Shift adds to a region selection and Alt subtracts. Clicking
blank space or pressing Escape clears selected vertices first, then objects.
Escape during a drag cancels the preview.

Modeling edits the base geometry or a writable keyform. Warp controls become
the region target once a control is selected. While vertices are selected,
canvas shortcuts for whole-object deletion and clipboard operations are
disabled. Use Mesh Edit for topology changes.

In Animation, selecting vertices leaves the motion unchanged. Dragging them
with a writable motion previews Mesh Deform at the timeline write time.
Release writes one key per affected mesh in a single undo step. With timeline
focus, Select All targets keys. Switching workspaces keeps each selection
separate.

## Object deletion

In Modeling, **Delete Object** is shared by the Edit menu, the Part and Deformer
row menus, the viewport context menu, and the configurable `edit.delete-object`
shortcut (Delete and Backspace by default). Shortcuts use keyboard focus before
pointer hover and leave text editing and timeline deletion to their own controls.
In Mesh Edit, the same keys delete selected geometry instead of the mesh object.
Right-clicking a selected row uses the current selection; another row targets
only that object. Part tree deletion includes organization descendants, while
Deformer tree and viewport deletion include deformation descendants. Owned
bindings are removed with their targets. Every object deletion requires a review of
the frozen deletion list and explicit confirmation, with Cancel focused initially.
Completing or recalculating the review never deletes objects automatically.
A single-object confirmation names the object directly; larger deletions list the
objects and why they are included. Required choices show the reason before the
replacement controls. Reference updates, IDs, attached records and conversion
reports are behind **View details**. Choose whether to keep a
group's contents with scope tabs. Impact report tabs switch between deletion,
dependency and blocking details; technical report tabs appear under **View details**.
Choosing replacements or changing
the scope updates the preview automatically; **Recheck impact** is available in
technical details. Replacement actions stay disabled until a target is selected.
Each deletion is one undo step.
Locked objects (including inherited locks and locked descendants) and references
from outside the deletion set block the operation. Menu labels stay short; clicking
an unavailable action explains the reason in the status bar without changing the
document. This feedback is shared by creation and other object context menus.
Changing the document or workspace expires an open deletion menu or review.

## Mesh Edit

Select one or more meshes before entering Mesh Edit. Double-click a mesh with
the Select tool to enter directly; an existing all-mesh selection is retained
when it contains that mesh. The second press only enters the mode and does not
create or drag a point. Box and lasso selection can
span them; selected points move and delete together in one undo step, while each
mesh keeps its own topology. A rejected operation retains the last valid result
for the whole group. Separate Box and Lasso buttons in the secondary toolbar choose
the selection shape; point picking, dragging, creation and deletion work in both
states. Clicking a mesh makes it current for point creation,
generation and source-image padding; the secondary toolbar names that mesh.
Source-image view is available when editing a single mesh. Multi-mesh sessions
use distinct ownership colors for topology lines and point borders, with selected
points filled in the same hue. Switching the current mesh or reordering selection
retains its color for the open document. The current mesh name has a matching swatch.

To continue on another mesh, select its row in the hierarchy or choose its name
from the canvas context menu. Mesh Edit keeps the current tool and starts with
an empty vertex selection on the new mesh. Undo still reaches edits made on the
previous mesh.

Mesh Edit retains the complete model and its current camera. The selected mesh's
handles and artwork follow ordinary parameters, BlendShapes and parent deformers,
before Glue attachment. Glue is suspended only in the viewport editing the mesh;
other viewports and Runtime/export retain the final pose. Picking maps these
unglued triangles back to UVs; drags freeze the source pose, invert the parent
deformation and resample all stored shapes through the resulting UVs. No authored
keyform needs to be selected. Exiting Mesh Edit restores Glue attachment.

The image button switches to **Edit on source image** for an optional pixel-space
UV view. Both views allow topology editing, retain selection and use separate cameras.
Switching settles the active drag. Folded or singular poses explain an ambiguous
inverse and retain the last valid candidate; the source view remains available.
Other Modeling viewports retain their model view and cannot acquire this edit gesture.

New and moved points resample every stored shape from the operation's frozen UV
source. Bound endpoints are represented by one square Glue marker at their
midpoint, replacing both endpoint editing markers. Both meshes' incident topology
edges converge on this marker, retaining their ownership colors; edge picking and
highlights use the same positions. The marker retains its yellow Glue outline,
without an additional control point or relationship line. Clicking or box-selecting the Glue
point selects the pair; Shift adds and Alt removes it. The former endpoint
positions no longer participate in point picking or region selection. Dragging
the Glue point moves the pair in one Undo step; Unbind restores both separate
vertex markers. Artwork retains its pre-Glue pose while in Mesh Edit. Locked
bindings cannot be dragged.
Deleting a referenced endpoint requires releasing its pair first. Outside-domain operations explain their refusal
without closing the mode. Interior generation retains identities and Glue; edge
and full rebuilds require that no old vertex is referenced. A generation preview
is applied explicitly; saving only settles an active point drag.

The secondary toolbar's **Expand source image** adds 32 transparent pixels on
each side per click. It remaps UVs without moving the artwork or resampling
stored shapes; image and UV changes share one undo step. The extra space allows
an affine mesh's outline to extend beyond the original image. Existing
deformation sampling domains still apply to meshes with dependencies.

## Glue

Create and remove Glue connections in **Mesh Edit**. Select two meshes and choose
**Add Glue point**. Each click in their overlapping area inserts or reuses one
vertex on each mesh and binds them immediately, showing a single Glue point. Point creation and binding are one atomic Undo step. If either side or
the binding cannot be edited, the entire click leaves both meshes unchanged.
The tool stays active for adding more points to the same seam. Clicking an
existing binding control selects it without creating duplicate points or history;
its drag behavior remains available. A canceled or dragged empty-space click
creates nothing. Choosing a selection tool exits Add Glue point mode.

You can also select one existing vertex on each side (Shift adds the second
selection) and click **Bind**. The vertices need not overlap: a new Glue uses
equal weights and full attachment, so both endpoints meet at their midpoint
after leaving Mesh Edit. While editing, the artwork retains its pre-Glue pose
and both sides' topology edges meet at the merged marker. Existing
seams retain their attachment value and parameter bindings. Batch binding
requires uniquely matching coincident points; bind separated pairs individually.
**Unbind** removes the selected connections while retaining mesh vertices, which
Add Glue point can reuse when reconnecting.

Mesh Edit presents Add Glue point, Bind, Unbind and **Edit Glue weights** as
icon buttons in one row, separated from the mesh tools by a vertical rule.
Tooltips supply their names and binding guidance; no hint row occupies the
canvas. The seam target dropdown is hidden: the first binding creates a Glue
and subsequent points use the current target. **Edit Glue weights** exits
Mesh Edit and selects that Glue for painting. **Edit connections in Mesh Edit**
restores the seam's two meshes and its identity for adding or removing connections.

The Glue tool uses the same brush-and-junction icon as **Edit Glue weights**.
With no single Glue selected, it shows all visible, in-scope Glue labels and
waits for a label click; brush controls and colors appear only after choosing a
target. Labels remain available for switching targets without painting or
adding history. Locked labels are gray and expose the restriction when selected.

Weight color covers the selected Glue's two mesh surfaces: A is red and B green.
Unglued vertices retain their own mesh's color; bound vertices mix the two hues
using the attachment coefficients, and the colors interpolate across the mesh's
triangles. This is a display of the current stored weights, independent of the
overall Attachment parameter. Brush edits and cancellation update the color
immediately. Weight color opacity under Brush settings affects this surface
display; zero hides it while leaving labels and connection markers available.
The brush buttons use matching colored icons, replacing repeated A/B badges at
every connection. Leaving the weight tool hides the surface colors.

The weight toolbar shares Mesh Edit's single-row layout and icon-button styling.
Vertical rules separate navigation, brush modes and settings. Follow A/B,
Reattach and Release both have icon buttons; strength and diameter retain compact
numeric fields, while shape, hardness, angle, opacity and single-side brushes
remain under the settings icon. Names, modifier guidance and restrictions live
in tooltips, with no target/count header or hint rows on the canvas. Single-side
brushes tint the settings icon red or green while active. Whole-seam presets in
Properties replace local brush edits.
The toolbar has no Done button; switching to the primary Select tool exits
weight editing. The primary toolbar places Edit Glue weights after Mesh Edit.
A stroke commits one Undo step on release and cancels with Escape. Both meshes
and the Glue must be visible and unlocked. Overall Attachment remains a separate
parameter/keyform value; weights are stored per connection.
Imported weight sums may exceed one by up to `1e-6` from floating-point rounding
and remain editable. Opening the tool preserves the imported values; edited
pairs return to the brush domain, and cancellation or Undo restores the exact
source weights.

This division follows the [Cubism Glue setup workflow](https://docs.live2d.com/en/cubism-editor-manual/glue/):
prepare overlapping vertices while editing both meshes, bind the selected
vertices, then leave Mesh Edit for weight adjustment. Zipzi uses an explicit
simultaneous-insertion toggle rather than Cubism's active-mesh selection UI.

## Mesh generation controls

The editor's adaptive mesh controls use source pixels. Initial spacing and
scrub increments scale with the longer texture dimension. For a 2048 × 1024
texture, edge spacing starts at 500 px, interior spacing at 130 px, outer margin
at 6 px and edge width at 16 px. The single-row outer margin starts at 6 px for
every texture size. The defaults and scaling rules are defined in
[`mesh_generation_controls.rs`](src/ui/mesh_generation_controls.rs); see the
[adaptive mesh reference](../zipzi-sdk/src/adaptive_mesh/README.md) for
the generator and its limits.

## Deformer selection benchmark

The opt-in selection workload alternates between two deformers in a native
window and verifies that the inspector follows without adding history entries:

```sh
cargo build --locked --release -p zipzi-editor --features test-support
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_CONFIG_DIR="$PWD/target/selection-config" \
  ZIPZI_WINDOW_BENCH=1 ZIPZI_FRAME_TRACE="$PWD/target/selection-trace.jsonl" \
  ZIPZI_BENCH_MODEL=/absolute/path/to/model.zipzi \
  ZIPZI_BENCH_DEFORMER_SELECTION=1 ZIPZI_BENCH_SAMPLES=12 ZIPZI_BENCH_WARMUP=2 \
  target/release/zipzi-editor
```

The default targets are the first two deformers. Set
`ZIPZI_BENCH_SELECTION_OBJECTS=id1,id2` to select two specific objects, including
deep leaves with many potential parents. The trace records `selection_tick`,
`selection_dispatch_end` and `deformer_parent_choices`, alongside native draw
and presentation events. Command injection excludes OS input delivery and tree
hit testing. Each run requires a new trace path; existing traces are preserved.

## Distribution

`./tools/build-editor-app.sh` builds a macOS app bundle. Windows portable
archives are built with `tools/packaging/package_windows.py`. See
[distribution commands and verification](../../tools/README.md#local-distribution-artifacts)
and the [release guide](../../docs/RELEASING.md) for artifacts and prerequisites.

## Source map

- `src/main.rs`, `src/lib.rs`: application entry point and library.
- `src/workspace/`, `src/panels/`, `src/properties/`: workspaces and editing UI.
- `src/viewports/`, `src/preview.rs`, `src/presentation.rs`: canvas and previews.
- `src/input_routing/`, `src/commands.rs`, `src/keybindings.rs`: input and commands.
- `src/host.rs`, `src/ipc.rs`, `src/worker.rs`: resident host, IPC and background work.
- `assets/`: icons and localization resources.
- `headless_tests/`, `tests/`, `acceptance/`: UI logic and native acceptance tests.

The `debug-tools` feature enables GPUI FPS tools; `bench-instrumentation` enables
editing-chain instrumentation. See the [UI performance reference](../../docs/references/ui-performance.md)
and [benchmarks](../../tools/README.md#benchmarks-and-research-tools) when
working on performance.

The editor is licensed **GPL-3.0-only** and is not published to crates.io.
Distribution requires its assets, workspace patches and
[third-party notices](../../LICENSING.md).
