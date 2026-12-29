# Editor workflows

[Editor setup and tests](README.md)

## Locate the selection

Use **Show selected object** at the right of the Parts, Deformers or Bones header to clear that tree’s filters, expand the selected object’s ancestors and scroll to its row. With several objects selected, the button follows the last one supported by that tree. In Draw Order the same button expands the enclosing groups and reveals the row that owns the drawing priority. For a mesh assigned to a slot, this is the slot row.

In **Parameters**, use **Show selected object** beside the legend to reveal the current parameter or group. Switching to a parameter tab in **Function Editor** also reveals its row when the Parameters panel is visible. The panel expands the parent groups and keeps the related-parameter filter unless it hides the target.

## Function Editor

Use **Window → Search assets** to find a motion, expression or reusable function. You can assign a shortcut to **Search assets**. Search by name, group, ID or type. Click a name to open a tab. Middle-click the tab to close it. To edit a character input, double-click its name in **Parameters**.

Turn on **Onion skin** in the Function Editor toolbar. A time ruler starts with two frames on either side of the playhead, one frame apart. At frame 60 the red references are 58 and 59 and the blue references are 61 and 62. Use **−** and **+** on the strip below the ruler to change the interval. References stop at the ends unless you enable **Wrap ends** in the onion skin settings. This is independent of looping playback.

Use the arrow beside **Onion skin** to adjust each side’s count and color or switch sampling modes. **Adjacent keys** follows the nearest distinct keys across active tracks, so spacing can vary. A value ruler starts with one adjacent key on each side. **Fixed interval** uses frames on a time ruler and a percentage of the range on a value ruler. The two ruler types remember their own sampling settings. Choose **None** and enable **Mesh**, **Bones** or **Deformers** to see just the guides.

Click a triangle to pin that automatic reference, click an empty position to add a pin, or use the pin button for the current position. Drag a diamond to move it, press Escape to cancel a drag, or double-click to remove it. Right-click empty space to clear pins on this axis. A pin at the playhead stays visible in the strip without drawing a duplicate pose. Solo and Mute affect the references. Appearance is shared within an open document. Pins belong to individual axes. Closing the document clears the settings and pins. Neither affects Undo or exports.

Use the filter beside the **Assets** search field to show any combination of types. Choose **All** or **None** to start over. Both layouts start with all types visible. Use **+** in the **Assets** title bar to create an asset. **Show current asset** clears the filters and scrolls to the active asset. Expand a type or a motion group to see its contents. Selection, context menus and drag handles work in the same tree even while filtering. Shift selects a range of visible objects of the same type.

- **Motions** shows entry motions (zero direct calls) first. This ordering applies within each group and among ungrouped motions, preserving the order of peers. A small number shows direct calls to the source. Repeated registrations share this count. Changing the view leaves the saved registration order intact. Click the current registration to keep the playhead. Double-click a playable motion to restart it. Copy a registration to reuse its source or copy the motion content to make a separate source.
- **Expressions** opens the selected expression for editing. The eye previews it or removes just that expression from the preview. Clear all previews from the **Expressions** heading.
- **Functions** lists named definitions, including ones with no calls. Create a function with **+**. Right-click a definition to rename, duplicate or delete it. Remove incoming calls before deleting a definition.
- **Physics** manages parameter physics groups in execution order. Inspect inputs, outputs, particles and shared rigs in **Properties**. Bone physics and solver order stay in **Constraints**. The link button on a Slider or Function constraint opens its source.
- **Pose** opens the group’s members and links in the pose inspector.

Select an object and open **Relations** beside **Properties**. **Uses** shows dependencies and **Used by** shows dependents. Expand the arrow next to a name to follow the same direction one level deeper. Each group counts distinct neighbors. Hover for the relationship and call IDs. Search filters the open branches and keeps matching rows with their ancestors. Pin the inspected object to keep the tree while navigating. Click a caller to locate its first matching call. Opening an expression this way leaves its preview unchanged. **Back** restores the prior function. Use **Add** in the Function Editor to insert a call.

Use the visibility and lock buttons in the hierarchy while editing a function. These flags are saved with the project and support Undo. They leave animation keys unchanged. Parent previews are read-only. In the viewport header, use **Preview effects** to enable expressions, motion fades or physics. With a motion open, enabling any effect makes the preview read-only. Turn off the last effect to return to editing.

Click an editable track in the overview to select it and move the cursor. Press **K** to fill a missing key at the cursor. Repeating **K** keeps the stored value. Double-click an empty spot on the track to insert the sampled value there. A hollow diamond adds a key and a filled diamond removes it when removal is available.

Double-click an editable numeric key to enter its position and value separated by a comma. On a child motion these are the parent frame and source frame. Drag a key to move it, or right-click it for key commands and available interpolation options.

Choose **Add** in the active tab. In Motion and Parameter, search within a category and select a result. Choose **Add** or double-click to insert ordinary items. Draw order uses the current value. For rotation overrides and motions with discrete outputs, review the fields below the results before applying. For a joint property, choose the second axis in the same window. **Back** restores the previous search. With search focused, use the arrow keys to select a result and Enter to activate it. In a definition, choose an input, operation or reusable function. You can edit proposed names and values below the options. Press **Esc** to discard a pending change.

- **Motions.** Choose a category and search by name or runtime ID. Click a parameter or property to key it at the playhead, or choose a motion or function to insert a call. Click the diamond on a child motion row to add or remove a sample key at the current parent frame. Removing the last key holds the child at its current frame. Entering a frame number writes the sample value. Double-click the call name to edit the shared source. A curve appears when the sampling frame comes from a curve on the current axis. Open **… → Curve settings** before the sampling frame to edit a local mapping. The context bar can preview the parent pose and return to the caller.
- **Parameters.** Double-click a parameter name to open its axis in a separate tab. Opening the same parameter again selects its existing tab. Choose **Driver** in the Function Editor to edit links, blend modes, weights and order. **Relations** shows the functions using the parameter. In shape editing the key uses the isolated input coordinate. Linked preview also shows the effective value. Click a hollow diamond or select rows and press **K** to key existing properties and shapes together. A filled diamond indicates a stored key. Use **Add → Ordinary shape · Sampling** to review changes to shared grids or add an axis to an existing shape.
- **Local curve keys.** Shift-click or Cmd-click (Ctrl-click on Windows) to add or remove individual keys on one editable curve. Drag a selected key to move the group. Shift-drag empty space to select a horizontal range. In Curves view, Cmd-drag (Ctrl-drag on Windows) to select by both position and value. Press Esc before releasing to keep the previous selection.
- **Bone channels.** On a parameter tab, choose **Add → Properties** and search for a bone. Each position, rotation, scale and shear component has independent keys. Position, rotation and shear store offsets. Scale stores a factor, with 1 leaving the incoming pose unchanged. To rewire a component or set its weight, right-click the bone in the Bone Tree and choose **Function source**.
- **Mesh properties.** Search **Add → Properties** for Opacity, Multiply or Screen. Each channel adds a signed local offset before blend shapes and inheritance. A single axis affects all other slices. On a joint ordinary shape choose the two-axis entry to start a separate neutral table. Select **Deform** to create a sparse geometry table. Select its row to direct vertex edits to that table. Opening a second axis and choosing joint Deform adds that dimension. Disconnecting a row leaves ordinary shapes intact.
- **Ordinary shapes.** Select meshes, Warps, bones, parts or Glue. Choose **Add → Ordinary shape · Sampling** to create bindings or extend existing grids. Check the targets and compare the cell counts before applying. **Current** fills missing coordinates on all dimensions of an existing row. The endpoint presets fill only the displayed axis and use its range midpoint. **Esc** cancels the draft.
- **Constraint and slot properties.** In the Constraints panel, open **Function source** on the constraint row to assign a fixed value or disconnect a channel even without a parameter. On a parameter tab, choose a configured solver input or one slot color component. IK switches hold their value until the next key. The available channels depend on the rig, path units and clock. Physics Reset stays on the motion timeline.
- **Attachments and order.** Choose a slot attachment or a drawing priority. Imported image sequences play automatically and are read-only. Before the first parameter key, the source has no effect. Choose ∅ to hide an attachment. Editing one member of a motion draw-order record preserves the others.
- **Glue and Offscreen.** Key Glue strength separately from vertex weights. At a stored Part sample, the Offscreen row shows the slot number and reference count. Changing opacity affects the entire slot. Choose **+** to create a local copy first, or **∅** to return to neutral. Inserting a sample between two references to the same slot keeps the reference.
- **BlendShape.** Use the shared row’s **+** and **−** controls to review the affected objects. Pressing **K** leaves shared samples alone. Choose another base before deleting the current base. A constrained change of base must preserve the result for every user. Edit constraint weights on their own driving axis.
- **Removing samples.** Selecting a stored horizontal sample and removing it deletes the entire slice, including cells on other fixed coordinates. To remove the axis, choose a stored slice to keep or resample at the cursor, clamped separately for each grid. Removing the last sample requires this choice. In binding management, open an axis or sample in the Function Editor to review it. Deleting the entire binding is a separate action.
- **Weight tables.** Open the weight source under **Driver** in the Function Editor. Choose an axis to insert a coordinate between two samples, move a sample or delete its slice. Sample numbers start at 1. Enter `2 = 10` to move the second sample to 10 or `2` to delete it. Review the affected calls and range. **Add another edit** lets you make several changes before applying them together. Moving an axis earlier in the order opens the final confirmation. Undo restores all original sample IDs and values.
- **Reusable functions.** Use **Add** for inputs and operations, then wire each operand to a constant, compatible input or local output. Name or expose outputs in the output menu. Under **Driver** in the Function Editor, preview assignments from one call and apply them together.
- **Expressions.** Open the expression to edit entries and blend modes. Its curve button opens a separate axis in seconds from activation. Editing the initial value preserves later keys.
- **Connections.** Each motion call appears once with its source frame. Click a call to expand or collapse its outputs. You can keep several calls open to compare values. Click a target to inspect it, use **↗** to open the source, and use **Back** to restore the previous view. In a reusable definition, drag a source to an operand or choose it in the source menu. Review the replacement before applying. The pencil disconnects the driver and accepts a constant. Use extraction to reuse a pure branch and its dependencies.
- **Result inspection.** Use **Trace frame** on a mesh to inspect the displayed frame. Refresh an older trace before following a source. Return to the same position after editing to compare the result.

Use **… → Layout** to switch, save or restore layouts. Layout is shared by the window and each document keeps its own editing target. Shortcut overrides in `keybindings.json` use the [command catalog](../zipzi-editor-core/src/commands/catalog.rs).

[Workbench implementation and acceptance](../../docs/archive/plans/function-editor-ui.md) · [Function port and property semantics](../../docs/archive/plans/function-v4.md)

## Parameters panel

Creating, opening or importing a project starts in **Setup**. Switching back to a project already open preserves its editing target.

In **Setup**, move a parameter slider or two-axis pad, click an expression’s eye in **Assets**, or choose **Setup ▾ → Start Preview**. Press **T** to enter or exit Setup preview. Mouse interaction, automatic blink, breathing and physics are selected by default. Clear any you want to omit before starting. During preview, changes apply immediately. These controls share a read-only preview marked by the red light next to **Setup**. Use the parameter panel for manual input while trying an expression, mouse tracking or physics. Releasing the mouse ends the pointer override. The sliders keep their values.

Choose **Exit Preview**, click **Setup** or press **Esc** to stop the preview and restore the previous inputs. The next slider, pad or expression preview reuses your selected effects until you close the document. Resetting the sliders keeps the preview open. **Setup ▾ → Interaction Settings** exits preview so you can edit mouse bindings and configure the parameters used by effects. Previewing adds no keys or undo entries.

Double-click a parameter to open its axis. Switch axes using the parameter tabs or click another name in **Parameters**. Adjust the other sliders there to choose which pose to edit. Choose **Add** and search for a parameter, bone component, mesh property, constraint input, slot property, motion or reusable function. A new parameter contribution starts at zero in Add mode. A new rotation starts at zero offset. Constraint curves start at the setup value. Existing constraint inputs keep their source.

To bind a constraint input, open **Add → Rig constraint** in the parameter tab. Search by constraint or channel name, then choose the source or create a curve. A link icon marks an input that already has a source. Use the same menu to restore the setup value. **Relations** lists the driven channels under the parameter and the driving parameters under the constraint.

With a normal parameter axis open in **Edit Shape**, drag a mesh, Warp or bone at an interpolated position to create a keyform from the current pose. Auto Keyform is always on. Selecting points alone adds nothing. **Esc** cancels the drag and its new sample. **Undo** reverses both together. Removing the final keyform of a private ordinary Mesh, Warp or Bone binding removes that binding and exposes the original base shape. The object and parameter remain.

Shift-click property and shape rows, then press **K** to fill missing keys on visible rows in one undo step. A diamond acts on one row. Clicking a filled property diamond removes its key. Removing the last key requires confirmation to disconnect the application. A filled shape diamond represents a complete stored coordinate. Click the filled diamond or right-click a sample point on the shape track and choose **Remove** to review the whole slice and the shape counts before and after removal. Press **Esc** to cancel. Switch out of linked preview and unlock the targets before editing.

Create bindings and apply presets in the Function Editor under **Add → Ordinary shape · Sampling**. The pad shows intersections only when both axes belong to the same grid. On a repeating axis the edit coordinate can differ from the evaluated value at the upper endpoint.

Each diamond on a slider or pad marks one sampled position, even when several properties share it. The current value is a dot between keys and a ring on a key. Selecting an object highlights its keys in blue. Clearing the selection restores the default text color and gray diamonds. A blue parameter name means the parameter controls the selection directly. A link indicates an indirect influence, such as a constraint driving a selected bone. Both can appear together. A direct input can have a blue name without any local samples.

**Only show parameters related to the selection** keeps direct and indirect influences. With the selection cleared, all parameters are visible and the filter stays on. Selecting property rows narrows the highlights to the visible selected rows and their axes. If search hides all of them, highlights follow the object selection again. Click a shared row name to inspect its own samples. Shared tables keep their separate editing controls.

In Motion, click a model key point to use its exact value at the playhead or drag from it to adjust the value. The row diamond controls motion keys. Model editing tools stay disabled.

## Solo and mute on a parameter axis

The Function Editor groups direct property curves and shape rows by object. Use the arrow to fold a group. Search temporarily reveals matching rows. **K** fills only visible selected rows.

Click **S** to preview selected rows on this axis or **M** to leave them out. Group buttons include all children, even when folded or filtered by search. An ordinary shape and its attached columns preview together. Other axes, shared sample tables and source references keep their normal behavior. Use the badge beside search to compare with the full pose, or **×** to clear. Switching axes or leaving the parameter tab clears the preview. These controls leave the project and undo history unchanged.

## Solo and mute in a motion

In the local motion view, click **S** to preview only selected tracks or **M** to exclude them. Click more rows to combine them, or click a selected row again to remove it. Switching between S and M starts a new selection. Group buttons affect the entire group, including rows hidden by search or folding. A call button affects that occurrence only.

Dimmed rows remain editable. A soloed parameter may depend on a separate weight track. Include both to see the combined motion. The controls cover parameter tracks, bone scalar tracks, slot attachments and independent motion calls. Solo requires every channel in the motion to support isolation.

Click the **S · count** or **M · count** badge beside search to compare with the full motion at the same time. Click **Full** to return or **×** to clear. Switching motions or opening the result clears the selection. These controls leave history, saved projects, exports and SDK requests unchanged.

## Animation interval curves

Select starting keys in the Dope Sheet or Curves view, or click a segment. Open the menu beside the curve toggle to edit the interval to the next key. Available modes include Linear, Auto Smooth, Bezier, Step and Inverse Step. Bezier presets marked `≈` are approximations. Choose **Tidy** to restore straight thirds.

Frame Step holds the channel value every N frames from the interval's start at the motion FPS. Off or N=1 evaluates continuously. Inserting a key starts a new interval grid. The Motion view samples raw channel values. Fades, mixing and physics can still change the full-effects result.

Properties exposes exact handles and preserves untouched fields on mixed selections. Dragging a numeric control previews a Draft. Release commits one undo step. Escape cancels. [Export and round-trip behavior](../zipzi-project/FORMAT.md)

## Modeling

- **Bones and Warps.** Choose **New Bone** to create a joint or **New Warp** for a lattice. Drag a bone’s pivot to move it, use the ring to rotate it and drag the axis grips to change scale. Imported Cubism rotation joints start with a bone length of zero. Set the length in Properties to give a joint a visible shaft. A joint directly under a Warp stores its position in the Warp’s UV space.
- **Bone shear.** Drag either short arc outside the rotation ring around the pivot. On a horizontal bone pointing right, the left arc turns the X axis and the upper arc turns the Y axis. Each grip changes only its own shear angle. Hover to see the axis name and guide, or choose **View → Tools → Shear bone** to show only the shear grips. Hold **Shift** during the drag to snap the angle.
- **Display and compositing.** Use **Properties → Display** for hierarchy and viewport colors. Use a Part's **Offscreen drawing** property to composite its contents as a group.
- **Drawing order.** Select an object and press `=` or `-` to change priority by 10. Shift changes the step to 100. A slot's candidates share its priority. Release commits the preview and Escape cancels it.
- **Selection.** Shift adds or toggles selection and Alt removes. With meshes selected, box, lasso and canvas Select All target vertices. In a writable motion or parameter tab, drag mesh vertices or bone handles to preview a pose. Release to add missing keys and commit the change in one undo step. Press **Esc** to discard both.
- **Viewport keys.** With the viewport focused, press **K** to key selected meshes and bones. Existing keys stay in place. A motion stores mesh deformation or all bone transform channels at the playhead. A parameter uses the current input and fixed coordinates. Select the ordinary shape or Deform row when both are available. Bone handles edit local curves on the active axis. If another parameter drives the same channel, the editor keeps its contribution separate when writing the pose. Unbound targets start an ordinary shape on a normal parameter. With no rows yet for the selected meshes or bones, use **Add** or press **K** in the Function Editor to create the first shape. For a new mesh shape, the editor also samples the base at both limits so the mesh stays visible across the range.
- **Deletion.** Use **Delete Object** from the Edit menu or a context menu. Review the affected objects and dependencies before confirming. Locked objects or unresolved outside references can block deletion. Mesh Edit and the timeline handle their own Delete commands.

## Mesh Edit and Glue

Select meshes and enter **Mesh Edit**, or double-click a mesh with the Select tool. Move or delete selected points together while keeping each mesh's topology. The active mesh receives point creation, generation and source-image padding.

- In the posed view, drags invert the parent deformation and resample stored shapes using UVs. **Edit on source image** is available for a single mesh and uses pixel coordinates. Use it if a folded pose makes the inverse ambiguous.
- **Expand source image** adds 32 transparent pixels on each side and remaps UVs in one undo step. Interior generation retains vertex identities. Edge or full rebuilds require releasing vertex references first.
- To connect meshes, choose **Add Glue point** and click in the overlap, or select one point on each mesh and choose **Bind**. **Unbind** keeps the vertices. A paired point uses one marker while editing and moves as a unit.
- Choose **Edit Glue weights** to paint the seam. A is red and B is green. The surface colors show stored weights. Overall Attachment remains a separate parameter/keyform value. Release commits one stroke and Escape cancels.

[Mesh generation controls](README.md#mesh-generation-controls) · [Adaptive mesh reference](../zipzi-sdk/src/adaptive_mesh/README.md)
