# Edit a bone curve, check the pose and render a clip

This example moves a textured triangle one model unit in 15 frames. You can
run the Python blocks in order in one script with the installed SDK. The pose
checks run on CPU. The final section saves the project and writes the outputs
the host supports.

For `shot.parameter()`, see [easing with sparse keys](functions.md#ease-a-parameter-track).
For an image flipbook, start with [slot attachments](frame-animation.md).

## Find a blink

Local and Connected, CPU. Start with the [inventory](guide.md#inventory-an-unfamiliar-project)
on an existing Session. A separate Blink can have zero direct tracks. Check
`motion.calls`, `motion.applications` and `motion.presets`. For an eye parameter
sample its extremes and check the visible change. For attachment tracks inspect
**each** slot, including left and right eyes, and verify the selected mesh.

<!-- example: discover-switches -->
```python
from zipzi import values as v
from zipzi.docs import recipes

model = session.model
sequences = recipes.inspect_sequences(model)
for motion, track, mesh in sequences:
    print(motion.name, track.id, mesh.name, mesh.id, mesh.sequence_frame_count)
    for key in track.keys:
        print(key.frame, key.sequence.mode, key.sequence.index, key.sequence.delay)
switches = []
for motion in model.motions:
    for track in motion.tracks.filter(kind=v.MotionTrackKind.ATTACHMENT):
        slot = model.slots.by_id(track.target_id)
        print(motion.name, slot.name, slot.options())
        keys = tuple(track.keys)
        if keys:
            switches.append((motion, track, slot, keys))
            frames = motion.at([k.frame for k in keys]).sample(slots=[slot])
            for key, frame in zip(keys, frames, strict=True):
                print(key.id, key.frame, key.placeholder_id, frame.slots[slot.id])
```

If `sequences` contains the blink, [inspect its images and keys](frame-animation.md#inspect-an-imported-sequence).
One playback key can generate many image changes. Sample between keys too.
If both lists are empty, check [functions and parameter tracks](functions.md).
When none exist, verify available artwork or controls before creating a blink.
With multiple switches choose by the printed slot and track IDs. The next
fragment uses the single switch track created in [Functions](functions.md).
It writes only to a trial Draft and cancels it.

<!-- example: copy-switches -->
```python
(source, track, slot, keys), = switches
edit = model.edit()
trial = edit.motion("Blink copy", fps=24, end_frame=48)
trial.copy_attachment(track, source_frames=(keys[0].frame, keys[-1].frame), at=8)
with session.draft("Check independent blink", expected=model.version) as draft:
    edit.apply(draft)
    copy = draft.model.motions.by_id(trial.id)
    first, = copy.at(8).sample()
    assert first.slots[slot.id].placeholder_id == keys[0].placeholder_id
    draft.cancel()
```

For repeated checks, [recipes.py](recipes.py) provides
`inspect_switches(model)` for slot switches, `inspect_sequences(model)` for
direct mesh image tracks and
`compare_motion(before, after, tuple(range(91)))` for a publication and a
live candidate. This includes sequence states when available. Use matched PNG
previews to detect UV changes or new pixels under the same asset ID.
Capture the earlier frames before publishing if their source
will expire.

Choose a shorter source interval to start mid-blink. The held selection at
the start is copied once, including hidden state. Elapsed seconds are preserved
across frame rates, so retain fractional destination frames. The last selection
holds until another key. A second direct track on the same slot is rejected.
For live updates [reference a preset](functions.md#retime-one-occurrence).

### Native route

For a client without `session.model`, pin `source = session.source` and page
`QueryMotionSummaries`, then `QueryMotionTracks(clip=..., kind=v.MotionTrackKind.ATTACHMENT, ...)`.
Decode with `records(v.MotionSummary)` and `records(v.MotionTrackSummary)`.
Follow `next_offset` until None. Read `QueryMotionKeys` as `v.AttachmentKey`
and resolve `track.target_id` through `QueryObjects` with `ObjectKind.SLOT`.
Use `QueryMeshSummaries` for names. For bone hierarchy, slots and skin
mappings use `QueryCollection` and decode `BoneRecord.bone`, `Slot` and
`SkinRecord.skin` respectively. The [slot command](rig.md#read-and-edit-slot-animation)
writes a switch. [Functions](functions.md#native-wiring) shows the native
equivalents of a shared angle and weight. The triangle below shows motion
creation, sampling and delivery.

For image sequences use `MotionTrackKind.SEQUENCE`, `v.SequenceKey` and
`ObjectKind.MESH` instead. Read the ordered table from `mesh.sequence`.

## Start with a keyed bone

For the demo, create a Part, attach the triangle to a root bone and key its X
translation at 0 and 0.5 seconds in a 30 fps clip. If your project already has
a keyed bone, start at the next section with its session, clip ID and bone ID.
Use the rig and skinning examples for multi-bone characters.
[Bones, slots and FK poses](rig.md) · [Binding meshes and painting weights](skinning.md)

<!-- example: keyed-triangle -->
```python
from dataclasses import replace
from uuid import uuid4
import zipzi
from zipzi import values as v
from zipzi.docs import recipes

def keyed_triangle(session):
    _, mesh_id, _ = recipes.create_scene(session)
    part, bone, clip, track = (str(uuid4()) for _ in range(4))
    with session.draft("Bind and key the triangle") as draft:
        mesh, = draft.query(v.QueryObjects(addresses=(
            v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),
        ))).records(v.Mesh)
        draft.apply(
            v.CommandCreatePart(value=v.Part(id=part, runtime_id="Actor", name="Actor",
                                             parent_id="", enabled=True, draw_order=0)),
            v.CommandPutMesh(value=replace(mesh, part_id=part)),
            v.CommandCreateBoneSegment(part_id=v.PartId(value=part), spec=v.BoneSegmentSpec(
                id=bone, name="Root", endpoints=((0, 0), (1, 0)), meshes=(mesh_id,),
                context=v.ReparentContext(parameter_values={}, parameter_domain=(), edit_time_seconds=0))),
            v.CommandMotion(edit=v.MotionEditCreate(id=clip, name="Slide", registration_id=str(uuid4()),
                                                    destination=v.MotionContainerRoot())),
        )
        for time, value in ((0.0, 0.0), (0.5, 1.0)):
            draft.apply(v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteBoneKey(
                bone=bone, channel=v.BoneChannel.X, track_id=track, key_id=str(uuid4()),
                time=time, value=value)))
    return clip, bone
```

## Change a handle and measure its effect

`edit_bone_bezier` finds the bone and channel using paged track summaries. Give
it the exact time of the key that **starts** the interval. It checks whether the
host allows Bézier interpolation there, then uses the **end** key to address
the handle. Conversion and handle movement share one Draft batch.
Control time is in clip-local seconds. `X` and `Y` are translation offsets in
model units, `ROTATION`, `SHEAR_X` and `SHEAR_Y` are offsets in degrees, and
`SCALE_X` and `SCALE_Y` are multipliers with a neutral value of 1.0.

Sample the start, midpoint and end with `sample_clip_frames`. The example reads
the world-space joint origin from both the published document and the Draft.
An exception inside the Draft context cancels the edit. A successful publish
returns the exact revision to use for rendering.

<!-- example: check-bone-curve -->
```python
def shape_slide(session, clip, bone):
    def positions(source):
        report = recipes.sample_clip_frames(session, clip, (0, 7.5, 15),
                                            bones=v.BoneSelection(ids=(bone,)), source=source)
        return [frame["bones"][0]["world"]["origin"][0] for frame in report["frames"]]

    base = session.version
    before = positions(v.QuerySourcePublished(value=base))
    with session.draft("Ease the slide", expected=base) as draft:
        recipes.edit_bone_bezier(draft, clip, bone, v.BoneChannel.X, start_time=0.0,
                                 handle=v.MotionBezierHandle.CONTROL1,
                                 point=v.MotionPoint(time=0.1, value=0.9))
        after = positions(v.QuerySourceDraft(value=draft.source))
        assert after[0] == before[0] and after[2] == before[2]
        assert after[1] > before[1]
        publication = draft.publish()
    return v.QuerySourcePublished(value=v.Version.from_wire(publication["version"]))
```

The midpoint check assumes this demo's original linear motion. For an existing
rig, check the world position or axis that your edit should change. CPU clip
sampling also accepts `skin_weights=` for inspecting deformation at selected
vertices. Each selected bone has a `world` object with two-element XY arrays
for `origin`, `x_axis` and `y_axis`. The axes follow the evaluated pose,
including the bone's setup rotation. Each entry in
`frame["skin_weights"]["vertices"]` has a model-space `position` with `x` and
`y` fields and an `influences` list with `bone_id`, `weight` and `bind_local`.
Use `sample_animation` for layered preview playback with activation times in seconds.

Use `QueryMotionTracks` and `QueryMotionKeys` to discover authored key times.
A final key has no outgoing interval. Imported sample-only intervals and locked
tracks can reject conversion. Imported curves that fold back in time allow
value edits at the existing control time. To read that time, use
`track.data().content.segments` on the same source. Match `segment.end.id`
to the interval report's `end`. A Bézier segment's `segment.curve.control1`
and `segment.curve.control2` hold the authored times and values.
Easing presets apply to ordinary curves and editable bone channels. A
bone preset writes a Spine uniform cubic with ten parameter steps and
explicit handles. Frame Step remains specific to ordinary curves. The
host reports its reason for a rejected bone edit.

### Read the solved bone axes

With `SampleRequest(bones=v.BoneSelection(...))`, a decoded sample contains
`report["frames"][index]["bones"]`. A bone entry has this shape:

```json
{
  "bone_id": "bone-id",
  "parent_id": null,
  "name": "Vertical",
  "local_before_constraints": {
    "x": 0.0, "y": 0.0, "rotation": 90.0,
    "scale_x": 1.0, "scale_y": 1.0, "shear_x": 0.0, "shear_y": 0.0
  },
  "world": {"origin": [0.0, 0.0], "x_axis": [0.0, 1.0], "y_axis": [-1.0, 0.0]},
  "tip": [0.0, 10.0],
  "active": true,
  "directly_constrained": false,
  "hidden": false
}
```

Use `recipes.world_delta_to_local((dx, dy), parent_sample["world"])` to express
an intended world displacement in the sampled parent's basis. Pass `None` for
model-space parentage. With the axes above, moving 3 model units up is
`(3.0, 0.0)` in the sampled bone's frame. For an FK edit that needs to respect
the bone's inheritance mode, `CommandWriteBonePose` also accepts a world-space
target directly.

With a Connected session, a lost reply can interrupt the edit, sample or render
recipe. Catch `zipzi.OutcomeUnknown` inside the owning Runtime or Draft context
and pass the original exception to `zipzi.recover_call`. Recovery finishes the
same recipe, including resource cleanup. A recovered edit still belongs to its
Draft and a recovered render returns the original publication receipt.
[Recover a lost response](lifecycle.md#lost-responses-preserve-ownership-and-recover-the-original-call)

## Preview and deliver the same revision

Render the half-open authored range `[0, 16)` at 30 fps to include frames
0 through 15. The preview frame index is relative to the output sequence.
A fixed model-space rectangle keeps the camera still. Its coordinates are
`(min_x, min_y, max_x, max_y)` with Y increasing upwards. The preview PNG is read
on the client. The host writes the numbered PNGs and the MP4 to absolute
destinations. This example uses a new directory on the local host.

For a seamless export of a looping clip, pair `RenderRangeFullClip(cycles=1)`
with `exact_loop=True`. A 4-second clip at 60 fps produces 240 frames over
`[0, 4)`. The default full-clip loop includes the native hold tail. For odd
canvas dimensions in a 4:2:0 movie, use even `RenderSizePixels` with
`RenderFramingCropRoi` for a centered crop, or use `RenderSizeDensity` to
round up to even dimensions.

<!-- example: render-slide -->
```python
def render_slide(session, clip, source, directory):
    settings = v.RenderSettings(
        fps=v.RenderRate(num=30, den=1), range=v.RenderRangeAuthorFrames(start=0, end=16),
        size=v.RenderSizePixels(width=320, height=240),
        framing=v.RenderFramingFixedRoi(rect=(-0.5, -0.5, 2.5, 1.5)),
    )
    frames = v.RenderOutputFrames()
    scene = v.RenderSceneClip(clip=clip)
    capabilities = session.runtime.capabilities()
    if "render_preview_v1" in capabilities:
        with session.preview_render(scene, settings, frames, 7,
                                    v.RenderPreviewViewFit(width=160, height=120), source=source) as job:
            job.wait()
            with job.blob() as blob:
                (directory / "preview.png").write_bytes(recipes.read_all(blob))

    if "render_plan_v1" not in capabilities:
        return
    if "render_frames_v1" in capabilities:
        sequence = recipes.render_clip(session, clip, directory / "frames", settings, frames, source=source)
        print(sequence.destination, sequence.plan.time.frame_count, sequence.durable, sequence.warnings)
    if "render_movie_v1" in capabilities:
        movie = v.RenderOutputMovie(codec=v.RenderCodec.H264, quality=v.RenderQuality.STANDARD,
                                    background=(32, 32, 32))
        receipt = recipes.render_clip(session, clip, directory / "slide.mp4", settings, movie, source=source)
        print(receipt.destination, receipt.durable, receipt.warnings)
```

`render_clip` plans the selected output before publishing it. A rejected plan
reports blocking issue codes. For advisories, alternatives and estimates, use
`session.plan_render` directly. Movie backgrounds take three sRGB bytes (0–255).
The 4:2:0 encoder needs even pixel width and height (`ENCODER_ALIGNMENT`).
The default is `overwrite=False`. For an existing PNG directory,
`overwrite=True` requires a valid Zipzi-managed sequence. The host rejects
unmanaged directories with `UNMANAGED_DESTINATION`. Check the receipt for
durability warnings.

<!-- example: run-slide -->
```python
from contextlib import contextmanager
from pathlib import Path
from tempfile import mkdtemp

@contextmanager
def new_slide_session(runtime):
    session = runtime.sessions.create()
    try:
        yield session
    except zipzi.OutcomeUnknown:
        raise  # Keep the owners available to recover the original call.
    except BaseException:
        session.close(discard_modified=True)  # Only this demo's new document.
        raise
    else:
        session.close()

def run_slide(session, directory):
    clip, bone = keyed_triangle(session)
    source = shape_slide(session, clip, bone)
    with session.save(directory / "slide.zipzi") as job:
        saved = job.wait()
        print(saved["path"], saved["durable"], saved["warnings"])
    render_slide(session, clip, source, directory)

if __name__ == "__main__":
    with zipzi.local() as runtime, new_slide_session(runtime) as session:
        run_slide(session, Path(mkdtemp(prefix="zipzi-slide-")).resolve())
```

Use `zipzi.connect()` with a running Editor to run the same steps on that host.
`new_slide_session` closes the demo's document and releases its project path
after success. If a reply is lost, retain `runtime` and `session`, recover the
original call, then finish cleanup as described in the lifecycle guide.
For an existing native project, select its session with `open_or_attach`.
[Session ownership and recovery](lifecycle.md) · [Render method signatures](reference/runtime.md#zipzi-session-plan_render)

## Batch curve edits

For a fitted curve, pass consecutive commands to one `draft.apply`. The example
uses an existing clip ID (`clip`) and bone ID (`bone`) with a new rotation
channel. The clip must be at least one second long. Use seconds for time
and degrees for rotation. Use the start key for interpolation and the end
key for handles, with absolute time and value coordinates.

<!-- example: batch-curve-edits -->
```python
from uuid import uuid4
from zipzi import values as v

track_id, first, last = (str(uuid4()) for _ in range(3))
start = v.MotionKeyRef(track_id=track_id, key_id=first)
end = v.MotionKeyRef(track_id=track_id, key_id=last)
edits = [
    v.MotionCurveEditWriteBoneKey(
        bone=bone, channel=v.BoneChannel.ROTATION, track_id=track_id,
        key_id=key, time=t, value=value,
    )
    for key, t, value in ((first, 0, 0), (last, 1, 20))
]
edits.append(v.MotionCurveEditInterpolation(
    keys=(start,), kind=v.MotionInterpolation.BEZIER))
edits.extend([
    v.MotionCurveEditBezierHandle(
        end=end, handle=v.MotionBezierHandle.CONTROL1,
        point=v.MotionPoint(time=0.25, value=2)),
    v.MotionCurveEditBezierHandle(
        end=end, handle=v.MotionBezierHandle.CONTROL2,
        point=v.MotionPoint(time=0.75, value=18)),
])
results = draft.apply(*(v.CommandMotionCurve(clip=clip, edit=e) for e in edits))
```

Consecutive writes to bone keys and consecutive skeletal handle edits on
one clip each share validation. Interpolation changes separate these runs.
Each batch accepts up to 4,096 commands. Use multiple batches in one Draft
for larger edits and publish once for a single undo step.

When you own the entire animation, build `MotionClip.tracks` from
complete `TrackData` records in execution order. Set `skeletal_binding` to the
lookup name when a clip contains skeletal channels. Keep that name even when
removing the last channel. Use
`CommandCreateMotion(value=clip_record)` or
`CommandPutMotion(value=clip_record)`. A full replacement must include all
tracks, events and metadata you want to keep. To delete a clip and its
registrations, use `CommandMotion(edit=MotionEditDeleteClip(clip=clip))`.
