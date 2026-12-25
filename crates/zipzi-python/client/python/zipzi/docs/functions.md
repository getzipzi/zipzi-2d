# Drive a character and reuse its motion

Local or Connected, CPU. These examples use the client with `zipzi.animation`
(check `hasattr(zipzi.Session, "model")`). For direct commands see
[native wiring](#native-wiring). Run the fragments in order with a new empty
`session`. They publish an unsaved test rig. Check for `function_values`,
`function_bone_channels` and `function_inspection`. The rig uses an unmapped
eye slot so you can see the distinction between a selection and a mesh.
[Add artwork and skins](rig.md) for a visible blink.
For a blink that swaps images on a single mesh, follow
[Drive a blink with a parameter](frame-animation.md#drive-a-blink-with-a-parameter).

## One control and a head

<!-- example: small-actor -->
```python
from uuid import uuid4
from zipzi import animation as a, values as v

part, head_id, slot_id, opened, closed = (str(uuid4()) for _ in range(5))
rest = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
with session.draft("Actor") as d:
    d.apply(
        v.CommandCreatePart(value=v.Part(id=part, name="Actor", runtime_id=part,
                                         parent_id="", enabled=True, draw_order=0)),
        v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
            id=head_id, name="Head", length=10, inherit=v.Inherit.NORMAL, setup=rest)),
        v.CommandRig(edit=v.RigEditCreateSlot(
            id=slot_id, bone=head_id, name="Eyes",
            placeholders=(v.Placeholder(id=opened, name="Eyes"),
                          v.Placeholder(id=closed, name="Closed")),
            setup_placeholder_id=opened)),
    )
```

<!-- example: shared-turn -->
```python
model = session.model
edit = model.edit()
controls = edit.create_parameters(*(
    v.ParameterCreateSpec(runtime_id=name, name=name, minimum=lo, maximum=1, default_value=0)
    for name, lo in (("Turn", -1), ("Amount", 0))))
fn = edit.define("Response", inputs={"turn": a.axis(-1, 1), "amount": a.axis(0, 1)})
angle = fn.curve("turn", {-1: -8, 0: 0, 1: 8}, unit=v.Unit.DEGREES)
weight = fn.curve("amount", {0: 0, 1: 1}, unit=v.Unit.WEIGHT)
fn.export({"angle": angle, "soft": angle * 0.25, "weight": weight})
response = edit.call(fn, at="listen", inputs={"turn": controls["Turn"], "amount": controls["Amount"]})
head = model.bones["Head"]
edit.drive_bone(head, v.BoneChannel.ROTATION, response["angle"], weight=response["weight"])
shot = edit.motion("Listen", fps=30, end_frame=90)
turn = shot.parameter(controls["Turn"], {0: 0, 28: 1, 90: 0})
strength = shot.parameter(controls["Amount"], {0: 0.8})
eyes = model.slots["Eyes"]
blink = shot.attachment(eyes, {28: eyes.placeholders["Closed"], 32: eyes.placeholders["Eyes"]})
with session.draft("Listen", expected=model.version) as d:
    edit.apply(d)
    candidate = d.model
    frame, = candidate.motions.by_id(shot.id).at(28).sample(bones=None)
    assert abs(frame.bones[head.id].local_before_constraints.rotation - 6.4) < 1e-5
    assert frame.slots[eyes.id].placeholder_id == closed
```

Before applying, reuse `response["soft"]` on a second bone with the same
weight for a smaller simultaneous offset. To delay hair tips, add a second
Turn-like parameter with a peak at frame 36, call the same definition at
`"hair"` with that parameter and Amount, and bind its soft output to the
tip. Test with Amount 0.4. Both offsets halve while the blink stays put.
For timing alone use `shot.bone(bone, v.BoneChannel.ROTATION, keys)`.
Rotation offsets use local counterclockwise degrees. Parent transforms and
constraints affect world rotation. Scale keys are multipliers.

Check [which meshes move](guide.md#inspect-a-posed-mesh-and-its-driving-bones)
before judging the delay from local keys alone.

Axes provide coordinates. A `v.DomainValue(unit=v.Unit.RATIO)` passes an
operand through `fn.input(port)` only to outputs that use it. Trying to sample
a value port as an axis fails. A Weight in [0, 1] controls an application.
For multiplication the left operand determines the output unit. Write
`angle * ratio` with Degrees on the left and a Ratio signal or number on
the right. Export before calling. Each call owns a local
ID and each binding returns an independent application ID. Use
`edit.set_weight(model.applications.by_id(id), 0.5)` for just one binding.

## Ease a parameter track

`shot.parameter()` uses Auto Smooth. Start with the frames you intend to
edit later (holds, peaks and reversals). For a particular easing law, keep
those keys and shape the intervals in the same Draft. This changes motion
timing. The function's `fn.curve()` maps input values to outputs.

Continue after Listen with two independent trials. Use a named preset for a
quick ease. For exact smoothstep, place the Bézier controls at one third and
two thirds of the interval, with the endpoint values. Time then advances
linearly and the value follows `3*u**2 - 2*u**3` for normalized time `u`.
Both choices give zero slope at each end. Use Auto Smooth for a continuous
pass through an intermediate key.

<!-- example: parameter-easing -->
```python
def ease_parameter(motion, track_id, *, preset=None):
    # A new parameter track in this Draft. Snapshot the keys before writing.
    keys = tuple(motion.tracks.by_id(track_id).keys)
    if len(keys) < 2:
        return []  # A constant Amount has no outgoing interval.

    def ref(key):
        return v.MotionKeyRef(track_id=track_id, key_id=key.id)

    def command(change):
        return v.CommandMotionCurve(clip=motion.id, edit=change)

    starts = tuple(ref(k) for k in keys[:-1])
    if preset is not None:
        return [command(v.MotionCurveEditEasingPreset(keys=starts, preset=preset))]

    edits = [command(v.MotionCurveEditInterpolation(
        keys=starts, kind=v.MotionInterpolation.BEZIER))]
    for left, right in zip(keys, keys[1:]):
        third = (right.time - left.time) / 3
        for handle, time, value in (
            (v.MotionBezierHandle.CONTROL1, left.time + third, left.value),
            (v.MotionBezierHandle.CONTROL2, right.time - third, right.value),
        ):
            edits.append(command(v.MotionCurveEditBezierHandle(
                end=ref(right), handle=handle, point=v.MotionPoint(time=time, value=value))))
    return edits

for preset in (v.MotionEasingPreset.SINE_IN_OUT, None):
    model = session.model
    control = model.parameters.by_runtime_id("Turn")
    edit = model.edit()
    trial = edit.motion("Ease test", fps=30, end_frame=60)
    track = trial.parameter(control, {0: 0, 24: 1, 60: 0})
    with session.draft("Check timing", expected=model.version) as d:
        edit.apply(d)
        motion = d.model.motions.by_id(trial.id)
        d.apply(*ease_parameter(motion, track.id, preset=preset))
        motion = d.model.motions.by_id(trial.id)
        assert motion.tracks.by_id(track.id).key_count == 3
        frames = motion.at([0, 6, 24, 33, 60]).sample()
        start, rising, peak, falling, end = [f.parameters[control.id] for f in frames]
        assert (start, peak, end) == (0, 1, 0)
        assert 0 < rising < 0.25 and 0.75 < falling < 1
        if preset is None:
            assert abs(rising - 0.15625) < 1e-5
            assert abs(falling - 0.84375) < 1e-5
        d.cancel()
```

Presets and interpolation use **start** keys. Handles use the **end** key
and clip-local **seconds** (`key.time`). The quarter points expose differences
that a midpoint can miss. To publish, keep the desired trial and omit
`d.cancel()`. For several new tracks, collect their commands before one
`d.apply(*commands)`, then resolve the motion again from `d.model`.
Check sharing and `QueryMotionIntervals` before editing an existing curve.
For skeletal channels use the [bone handle example](animation.md#change-a-handle-and-measure-its-effect).

## Retime one occurrence

Continue after Listen. Two calls read the same source at different times.
Only their chosen targets are applied. Events, physics resets and applications
requiring an outside weight cannot be copied. Repeated targets are rejected.

<!-- example: retime -->
```python
model = session.model
source = model.motions.by_id(shot.id)
edit = model.edit()
pair = edit.motion("Pair", fps=24, end_frame=24)
for name, port, peak in (("turn", "Turn", 12), ("amount", "Amount", 14)):
    call = pair.call(source, at=name, frames={0: 0, peak: 28, 24: 0})
    call.apply_presets(source.presets.for_parameter(model.parameters.by_runtime_id(port)))
with session.draft("Reference", expected=model.version) as d:
    edit.apply(d)

model = session.model
motion = model.motions.by_id(pair.id)
assert motion.track_count == 0 and len(motion.applications) == 2
key = motion.calls.by_path(("turn",)).clock.keys.at_frame(12)
edit = model.edit()
edit.set_clock_key(key, source_frame=0)
with session.draft("Try a clock change", expected=model.version) as d:
    edit.apply(d)
    candidate = d.model
    changed = candidate.motions.by_id(pair.id)
    assert changed.calls.by_path(("turn",)).clock.keys.by_id(key.id).source_frame == 0
    assert changed.calls.by_path(("amount",)).clock.keys.at_frame(14).source_frame == 28
    assert candidate.motions.by_id(shot.id).tracks.by_id(turn.id).keys.at_frame(28).value == 1
    d.cancel()
```

To change Listen itself use the [saved key exercise](diagnostics.md#change-a-saved-key)
**before** creating Pair. A shared parent definition is protected from local edits.

## Native wiring

For clients using native commands, allocate UUIDs, then send
`CommandCreateParameter(spec=...)` and one `CommandFunction(edits=...)` in a
Draft. Use `FunctionEditCreateComposite` with Control domains. Key each axis
with `FunctionEditScalarKey` in Degrees or Weight, remove its implicit export
with `FunctionEditRemoveOutput`, then declare named outputs using
`FunctionEditExportOutput` with output `"value"`. Use `FunctionEditAddCall` with
owner `"character"`, binding each port to `FunctionValueInput(input=parameter_id)`.
For each bone use `FunctionEditApplyBone` with that call ID, the chosen
`BoneChannel`, its scalar output and a `FunctionValueOutput` pointing to the Weight port. To see a full native parameter motion, inspect
`create_linear_motion` in [recipes.py](recipes.py). It builds a
`MotionTrackTargetProperty` with a `PropertyKeyParameter` and sends `CommandCreateMotion`. Choose values
within your parameter's range. The following single-key expansion is
equivalent to the Amount track above. It constructs one value offline.

<!-- example: native-amount -->
```python
amount_track = v.TrackData(
    id=str(uuid4()),
    binding=v.TrackBindingProperty(key=v.PropertyKeyParameter(parameter=controls["Amount"].id),
                                   contribution=v.Contribution.ABSOLUTE),
    content=v.TrackContentNumeric(
        before_first=v.BeforeFirst.EVALUATE,
        initial=v.MotionKey(id=str(uuid4()), time=0, value=0.8),
        segments=()),
    fade_in=0, fade_out=0, extensions={})
assert amount_track.content.initial.value == 0.8
```

Place it in a new clip's tracks and sample the same Draft. For segment
easing beyond the default smooth parameter curve or linear bone keys,
use native curve edits such as `edit_bone_bezier` in [recipes.py](recipes.py).
[Generated values](reference/index.md) · [Troubleshooting](diagnostics.md)
