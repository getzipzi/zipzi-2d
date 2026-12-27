"""Installed client behavior shared by Local and Connected."""

import json
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from unittest.mock import patch
from uuid import uuid4
import zipzi
from zipzi import values as v

FIXTURES = Path(__file__).resolve().parents[3] / "fixtures"
SMILE = FIXTURES / "function/scalar/smile-v53.zipzi"


def linked_sequence(session, *, animated):
    source = FIXTURES / "spine_compat/dating"
    data = json.loads((source / "sequence.json").read_text(encoding="utf-8"))
    data["slots"].append({"name": "linked", "bone": "root", "attachment": "copy"})
    attachments = data["skins"][0]["attachments"]
    base = attachments["sprite"]["tile"]
    base.update(
        type="mesh",
        path="tile" if animated else "tile0",
        uvs=[0, 0, 1, 0, 0, 1],
        triangles=[0, 1, 2],
        vertices=[0, 0, 1, 0, 0, 1],
    )
    child = dict(type="linkedmesh", path=base["path"], slot="sprite", source="tile")
    if animated:
        # The same key resolves to different frames in the two tables.
        child["sequence"] = {"count": 1, "start": 0}
    else:
        del base["sequence"], data["animations"]["seq"]
    attachments["linked"] = {"copy": child}
    with TemporaryDirectory() as tmp:
        path = Path(tmp) / "sequence.json"
        path.write_text(json.dumps(data), encoding="utf-8")
        for name in ("sequence.atlas", "tile.png"):
            shutil.copy(source / name, path.parent / name)
        with session.import_project(path, v.ImportFormat.SPINE) as job:
            job.wait()
    return session.model


def scene(session):
    part, head, neck, eyes = (str(uuid4()) for _ in range(4))
    rest = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
    with session.draft("Actor") as d:
        d.apply(
            v.CommandCreatePart(
                value=v.Part(
                    id=part,
                    name="Actor",
                    runtime_id=part,
                    parent_id="",
                    enabled=True,
                    draw_order=0,
                )
            ),
            *(
                v.CommandCreateBone(
                    part_id=v.PartId(value=part),
                    bone=v.Bone(
                        id=i,
                        name=name,
                        parent_id=v.SpaceParentIdBone(value=parent) if parent else None,
                        length=1,
                        inherit=v.Inherit.NORMAL,
                        setup=rest,
                    ),
                )
                for i, name, parent in [(neck, "Neck", None), (head, "Head", neck)]
            ),
            *(
                v.CommandRig(
                    edit=v.RigEditCreateSlot(
                        id=i, bone=head, name=name,
                        placeholders=(v.Placeholder(id=choice, name=name),),
                        setup_placeholder_id=choice,
                    )
                )
                for i, name, choice in [(eyes, "Eyes", str(uuid4())), (str(uuid4()), "Mouth", str(uuid4()))]
            ),
            *(
                v.CommandRig(
                    edit=v.RigEditCreatePlaceholder(
                        id=str(uuid4()), slot=eyes, name=name
                    )
                )
                for name in ("half", "low", "shut")
            ),
            *(
                v.CommandRig(edit=v.RigEditCreateSkin(id=str(uuid4()), name=name))
                for name in ("Day", "Night")
            ),
        )
    return session.model


def listen(session):
    from zipzi import animation as a, values as v

    model = session.model
    head, neck = model.bones["Head"], model.bones["Neck"]
    eyes = model.slots["Eyes"]
    p = eyes.placeholders

    edit = model.edit()
    controls = edit.create_parameters(
        v.ParameterCreateSpec(
            runtime_id="Turn", name="偏头", minimum=-1, maximum=1, default_value=0
        ),
        v.ParameterCreateSpec(
            runtime_id="ResponseAmount",
            name="回应幅度",
            minimum=0,
            maximum=1,
            default_value=0,
        ),
    )
    fn = edit.define(
        "ListenResponse",
        inputs={
            "turn": a.axis(-1, 1),
            "amount": a.axis(0, 1),
        },
    )
    angle = fn.curve("turn", {-1: -6.95, 0: 0, 1: 6.95}, unit=v.Unit.DEGREES)
    weight = fn.curve("amount", {0: 0, 1: 1}, unit=v.Unit.WEIGHT)
    fn.export({"head": angle, "neck": angle * (1.45 / 6.95), "strength": weight})

    call = edit.call(
        fn,
        at="listen",
        inputs={
            "turn": controls["Turn"],
            "amount": controls["ResponseAmount"],
        },
    )
    edit.drive_bone(head, v.BoneChannel.ROTATION, call["head"], weight=call["strength"])
    edit.drive_bone(neck, v.BoneChannel.ROTATION, call["neck"], weight=call["strength"])

    shot = edit.motion("听见了", fps=30, end_frame=90)
    strength = shot.parameter(controls["ResponseAmount"], {0: 0.8})
    turn = shot.parameter(
        controls["Turn"],
        {
            0: 0,
            7: 0,
            12: -0.105,
            28: 1,
            37: 0.879,
            47: 0.923,
            55: 0.805,
            72: -0.046,
            82: 0,
            90: 0,
        },
    )
    blink = shot.attachment(
        eyes,
        {
            0: p["Eyes"],
            28: p["half"],
            29: p["low"],
            30: p["shut"],
            32: p["low"],
            33: p["half"],
            35: p["Eyes"],
        },
    )

    return edit, fn, shot, strength, turn, blink


class AnimationCases:
    def test_shared_track_replacement_and_patch(self):
        from dataclasses import replace

        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = scene(session)
            edit = model.edit()
            params = edit.create_parameters(*(
                v.ParameterCreateSpec(runtime_id=n, name=n, minimum=0, maximum=1, default_value=0)
                for n in ("A", "B")
            ))
            shot = edit.motion("Share", fps=30, end_frame=30)
            a, b = (shot.parameter(params[n], {0: 0, 30: 1}) for n in ("A", "B"))
            with session.draft("Share") as draft:
                edit.apply(draft)
                draft.apply(v.CommandMotionCurve(clip=shot.id, edit=v.MotionCurveEditShare(
                    track=b.id, source_track=a.id,
                )))

            def read():
                motion = session.model.motions.by_id(shot.id)
                return motion.track_data(tuple(motion.tracks))

            before = read()
            first, second = (t.content.initial for t in before)
            self.assertNotEqual(first.id, second.id)

            def change(sharing, value):
                with session.draft("Replace shared") as draft:
                    draft.apply(v.CommandMotionTracks(
                        clip=shot.id, sharing=sharing, changes=(
                            v.TrackChangeReplaceContent(
                                track=b.id, content=replace(
                                    before[1].content, initial=replace(second, value=value),
                                ),
                            ),
                        ),
                    ))

            with self.assertRaisesRegex(zipzi.SdkFailure, "SHARED_MOTION_TRACK"):
                change(v.TrackSharing.REJECT, 0.25)
            self.assertEqual(read(), before)
            change(v.TrackSharing.LINKED, 0.5)
            self.assertEqual([t.content.initial for t in read()],
                             [replace(first, value=0.5), replace(second, value=0.5)])
            change(v.TrackSharing.INDEPENDENT, 0.75)
            self.assertEqual([t.content.initial for t in read()],
                             [replace(first, value=0.5), replace(second, value=0.75)])
            with session.draft("Patch") as draft:
                draft.apply(v.CommandMotionTracks(
                    clip=shot.id, sharing=v.TrackSharing.REJECT, changes=(
                        v.TrackChangePatch(edit=v.MotionCurveEditInterpolation(
                            keys=(v.MotionKeyRef(track_id=b.id, key_id=second.id),),
                            kind=v.MotionInterpolation.LINEAR,
                        )),
                    ),
                ))
            self.assertIsInstance(read()[1].content.segments[0].curve, v.MotionCurveLinear)

    def test_track_request_limits_and_multi_batch_rollback(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = scene(session)
            edit = model.edit()
            shot = edit.motion("Split", fps=30, end_frame=30)
            a = shot.bone(model.bones["Head"], v.BoneChannel.ROTATION, {0: 0, 30: 1})
            b = shot.slot_color(model.slots["Eyes"], v.SlotColorChannel.ALPHA, {0: 1})
            with session.draft("Create") as draft:
                edit.apply(draft)
            model = session.model
            motion = model.motions.by_id(shot.id)
            edit = model.edit()
            edit.edit_tracks(motion, v.TrackChangeDelete(track=a.id),
                             v.TrackChangeDelete(track=str(uuid4())))
            with patch("zipzi.animation._edit._TRACK_BATCH_BYTES", 1):
                with self.assertRaisesRegex(zipzi.SdkFailure, "RESOURCE_LIMIT"):
                    with session.draft() as draft:
                        edit.apply(draft)
            with patch("zipzi.animation._edit._TRACK_BATCH_BYTES", 90):
                with self.assertRaisesRegex(zipzi.SdkFailure, "MISSING_MOTION_TRACK"):
                    with session.draft() as draft:
                        with patch.object(draft, "apply", wraps=draft.apply) as calls:
                            try:
                                edit.apply(draft)
                            finally:
                                self.assertEqual(calls.call_count, 2)
            self.assertEqual(session.model.version, model.version)
            first, second = motion.tracks
            self.assertEqual((first.id, second.id), (a.id, b.id))
            edit = model.edit()
            edit.edit_tracks(motion, v.TrackChangePatch(edit=v.MotionCurveEditInterpolation(
                keys=(v.MotionKeyRef(track_id=a.id, key_id=first.keys.at_frame(0).id),),
                kind=v.MotionInterpolation.BEZIER,
            )))
            edit.set_handles(first, end_key_id=first.keys.at_frame(30).id,
                             controls=((10, 0.25), (20, 0.75)))
            edit.set_key(second.keys.at_frame(0), value=0.5)
            with session.draft() as draft:
                edit.apply(draft)
            first, second = session.model.motions.by_id(shot.id).tracks
            self.assertEqual(first.data().content.segments[0].curve.control1.value, 0.25)
            self.assertEqual(second.data().content.initial.value, 0.5)

    def test_mixed_numeric_group_matches_sequential_writes(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            source = FIXTURES / "spine_compat/dating/timed-tracks.json"
            with session.import_project(source, v.ImportFormat.SPINE) as job:
                job.wait()
            model = session.model
            slot = model.slots["empty"]
            bone = model.bones["root"]
            physics, = session.query(v.QueryCollection(
                kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=16,
            )).records(v.RigConstraint)
            edit = model.edit()
            p = edit.create_parameters(v.ParameterCreateSpec(
                runtime_id="Mix", name="Mix", minimum=0, maximum=1, default_value=0,
            ))["Mix"]
            shot = edit.motion("Numeric", fps=30, end_frame=30)
            param = shot.parameter(p, {0: 0, 30: 1})
            with session.draft("Create") as draft:
                edit.apply(draft)

            def uid():
                return str(uuid4())

            edits = (
                v.MotionCurveEditWriteBoneKey(bone=bone.id, channel=v.BoneChannel.X,
                    track_id=uid(), key_id=uid(), time=0, value=1),
                v.MotionCurveEditInsertKey(track=param.id, id=uid(), time=0.5, value=0.25),
                v.MotionCurveEditWriteSlotColorKey(slot=slot.id, channel=v.SlotColorChannel.ALPHA,
                    track_id=uid(), key_id=uid(), time=0, value=0.75),
                v.MotionCurveEditWriteConstraintKey(constraint=physics.id, channel=v.ConstraintChannel.DAMPING,
                    track_id=uid(), key_id=uid(), time=0, value=0.5),
            )
            commands = tuple(v.CommandMotionCurve(clip=shot.id, edit=e) for e in edits)
            address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=shot.id)

            def read():
                return session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)[0]

            before = read()
            with session.draft("Sequential") as draft:
                expected = tuple(draft.apply(cmd)[0] for cmd in commands)
            sequential = read()
            session.undo()
            self.assertEqual(read(), before)
            with session.draft("Grouped") as draft:
                self.assertEqual(draft.apply(*commands), expected)
            self.assertEqual(read(), sequential)
            session.undo()
            self.assertEqual(read(), before)

    def test_direct_track_batch_and_rollback(self):
        from dataclasses import replace

        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = scene(session)
            edit = model.edit()
            shot = edit.motion("Mixed batch", fps=30, end_frame=30)
            a = shot.bone(model.bones["Head"], v.BoneChannel.SCALE_X, {0: 1, 30: 2})
            b = shot.slot_color(model.slots["Eyes"], v.SlotColorChannel.ALPHA, {0: 1, 30: 0})
            with session.draft("Create") as draft:
                self.assertEqual(len(edit.apply(draft)), 1)
            model = session.model
            motion = model.motions.by_id(shot.id)
            first, second = motion.tracks
            self.assertEqual((first.id, second.id), (a.id, b.id))
            bone, slot = motion.track_data((first, second))
            self.assertEqual(bone.binding.contribution, v.Contribution.FACTOR)
            self.assertIsInstance(slot.content.segments[0].curve, v.MotionCurveLinear)
            updated = replace(bone.content, initial=replace(bone.content.initial, value=1.5))
            edit = model.edit()
            edit.replace_tracks(motion, {first: updated})
            with session.draft("Replace one") as draft:
                self.assertEqual(len(edit.apply(draft)), 1)
            current = session.model.motions.by_id(shot.id)
            self.assertEqual(current.track_data(tuple(current.tracks)), (replace(bone, content=updated), slot))
            with self.assertRaisesRegex(zipzi.SdkFailure, "MISSING_MOTION_TRACK"):
                with session.draft("Reject all") as draft:
                    draft.apply(v.CommandMotionTracks(
                        clip=shot.id, sharing=v.TrackSharing.REJECT, changes=(
                            v.TrackChangeDelete(track=b.id),
                            v.TrackChangeDelete(track=str(uuid4())),
                        ),
                    ))
            session.undo()
            restored = session.model.motions.by_id(shot.id)
            self.assertEqual(restored.track_data(tuple(restored.tracks)), (bone, slot))
            with session.draft("Remove numeric tracks") as draft:
                draft.apply(v.CommandMotion(edit=v.MotionEditDeleteTracks(ids=(a.id, b.id))))
            empty = session.model.motions.by_id(shot.id)
            self.assertEqual(tuple(empty.tracks), ())
            address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=shot.id)
            record, = session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)
            self.assertEqual(record.skeletal_binding, shot.id)

    def test_mixed_clip_execution_and_display_order(self):
        from dataclasses import replace

        with self.factory() as runtime:
            session = runtime.sessions.create()
            actor = scene(session)
            head = actor.bones["Head"]
            eyes = actor.slots["Eyes"]
            ids = tuple(str(uuid4()) for _ in range(4))
            clip, bone, switch, opacity = ids
            def numeric(track, key, contribution, before_first, value):
                return v.TrackData(
                    id=track, extensions={},
                    binding=v.TrackBindingProperty(key=key, contribution=contribution),
                    content=v.TrackContentNumeric(
                        before_first=before_first, segments=(),
                        initial=v.MotionKey(id=str(uuid4()), time=0, value=value),
                    ),
                )
            rotation = numeric(
                bone, v.PropertyKeyBone(bone=head.id, channel=v.BoneChannel.ROTATION),
                v.Contribution.OFFSET, v.BeforeFirst.INACTIVE, 12,
            )
            hide = v.TrackData(
                id=switch, extensions={},
                binding=v.TrackBindingProperty(
                    key=v.PropertyKeySelection(member=v.StepTargetAttachment(slot=eyes.id)),
                    contribution=v.Contribution.SELECTION,
                ),
                content=v.TrackContentAttachment(keys=(
                    v.AttachmentKey(id=str(uuid4()), time=0, placeholder_id=None),
                )),
            )
            alpha = numeric(
                opacity, v.PropertyKeyModelOpacity(), v.Contribution.ABSOLUTE,
                v.BeforeFirst.EVALUATE, 0.75,
            )
            mixed = v.MotionClip(
                id=clip, name="Mixed", skeletal_binding="Rig", duration=1, fps=30,
                looping=False, restricted_beziers=False, events=(),
                tracks=(rotation, hide, alpha), track_order=(opacity, bone, switch),
                extensions={}, meta_extensions={},
            )
            def read():
                obj = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip)
                return session.query(v.QueryObjects(addresses=(obj,))).records(v.MotionClip)[0]

            with session.draft("Create mixed tracks") as draft:
                draft.apply(v.CommandCreateMotion(value=mixed))
            self.assertEqual(read(), mixed)
            motion = session.model.motions.by_id(clip)
            self.assertEqual(motion.track_data(motion.tracks), mixed.tracks)
            address = v.ObjectAddress(kind=v.ObjectKind.MOTION_TRACK, id=switch)
            self.assertEqual(session.query(v.QueryObjects(addresses=(address,))).records(v.TrackData), (hide,))
            order = (switch, opacity, bone)
            with session.draft("Display only") as draft:
                draft.apply(v.CommandMotion(edit=v.MotionEditReorderTracks(clip=clip, ids=order)))
            self.assertEqual(read(), replace(mixed, track_order=order))
            session.undo()
            self.assertEqual(read(), mixed)
            for invalid in (
                replace(mixed, track_order=(opacity,)),
                replace(mixed, skeletal_binding=None),
                replace(mixed, tracks=(replace(rotation, fade_in=1), hide, alpha)),
                # Activation is independent of the numeric binding. Only a
                # discrete attachment target is incompatible with these keys.
                replace(mixed, tracks=(replace(rotation, binding=hide.binding), hide, alpha)),
            ):
                with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                    draft.apply(v.CommandPutMotion(value=invalid))
                self.assertEqual(read(), mixed)
            with session.draft("Empty binding") as draft:
                draft.apply(v.CommandPutMotion(value=replace(mixed, tracks=(), track_order=())))
            self.assertEqual(read().skeletal_binding, "Rig")

    def test_animation_track_data(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = scene(session)
            head = model.bones["Head"]
            edit = model.edit()
            parameter = edit.create_parameters(v.ParameterCreateSpec(
                runtime_id="Mix", name="Mix", minimum=0, maximum=1, default_value=0,
            ))["Mix"]
            shot = edit.motion("Dense", fps=30, end_frame=300)
            dense = shot.parameter(parameter, {i: i % 2 for i in range(261)})
            bone = shot.bone(model.bones["Head"], v.BoneChannel.ROTATION, {0: 5})
            with session.draft("Dense") as draft:
                edit.apply(draft)
            motion = session.model.motions.by_id(shot.id)
            tracks = motion.tracks
            a, b = tracks.by_id(dense.id), tracks.by_id(bone.id)
            with patch.object(session, "query", wraps=session.query) as query:
                one, many = motion.track_data((b, a))
                self.assertEqual([c.args[0].offset for c in query.call_args_list], [0, 256])
            self.assertEqual(one.content.before_first, v.BeforeFirst.INACTIVE)
            self.assertEqual(one.content.initial.value, 5)
            self.assertEqual(one.content.segments, ())
            self.assertEqual(many.content.before_first, v.BeforeFirst.EVALUATE)
            self.assertEqual(many, a.data())
            self.assertEqual(
                [many.content.initial.id, *(s.end.id for s in many.content.segments)],
                [k.id for k in a.keys],
            )
            self.assertEqual(motion.track_data(()), ())
            with self.assertRaises(ValueError):
                motion.track_data((a, a))
            with session.draft() as draft:
                start = v.QueryMotionTrackData(clip=shot.id, tracks=(a.id,), offset=0, limit=1)
                page = draft.query(start)
                first, = page.records(v.TrackData)
                self.assertEqual(first.content.segments, many.content.segments[:1])
                draft.apply(v.CommandMotionCurve(clip=shot.id, edit=v.MotionCurveEditWriteBoneKey(
                    bone=head.id, channel=v.BoneChannel.ROTATION,
                    track_id=b.id, key_id=str(uuid4()), time=1, value=10,
                )))
                with self.assertRaisesRegex(zipzi.SdkFailure, "STALE_SOURCE"):
                    session.query(start, source=page.source)
                draft.cancel()

    def test_animation_warp_keys(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            part, warp, clip, track, key = (str(uuid4()) for _ in range(5))
            with session.draft("Warp motion") as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=part, name="Actor", runtime_id=part, parent_id="",
                        enabled=True, draw_order=0,
                    )),
                    v.CommandScene(edit=v.SceneEditCreate(
                        id=warp, name="Warp", part_id=part,
                        object=v.SceneCreateWarp(bounds=(0, 0, 1, 1)),
                    )),
                    v.CommandCreateMotion(value=v.MotionClip(
                        id=clip, name="Wave", duration=1, fps=30, looping=False,
                        restricted_beziers=False, track_order=(), tracks=(), events=(),
                        extensions={}, meta_extensions={},
                    )),
                    v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteWarpKey(
                        deformer=warp, track_id=track, key_id=key, time=0.5,
                    )),
                )
            motion = session.model.motions.by_id(clip)
            lattice, = motion.tracks.filter(kind=v.MotionTrackKind.WARP)
            self.assertEqual((lattice.id, lattice.target_id), (track, warp))
            record = lattice.keys.at_frame(15).record
            self.assertIsInstance(record, v.WarpKey)
            self.assertEqual(lattice.data().content.keys, (record,))
            self.assertEqual(record.id, key)
            self.assertEqual(len(record.offsets), (record.rows + 1) * (record.columns + 1))

    def test_animation_inventory(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            empty = s.model
            self.assertFalse(empty.parameters)
            model = scene(s)
            self.assertEqual([b.name for b in model.bones.tree()], ["Neck", "Head"])
            self.assertEqual(model.bones["Head"].parent, model.bones["Neck"])
            self.assertEqual(len(model.slots["Eyes"].options().mappings), 2)
            self.assertFalse(model.slots["Mouth"].placeholders.match("sh*"))
            with self.assertRaisesRegex(zipzi.SdkFailure, "STALE_SOURCE"):
                empty.describe()
            with s.open(SMILE) as job:
                job.wait()
            model = s.model
            with patch.object(s, "query", wraps=s.query) as query:
                self.assertEqual(len(set(m.id for m in model.meshes)), 34)
                self.assertEqual(query.call_count, 2)
                self.assertTrue(
                    all(
                        isinstance(c.args[0], v.QueryMeshSummaries)
                        for c in query.call_args_list
                    )
                )
            idle = model.motions["Idle"]
            self.assertEqual(idle.track_count, 0)
            self.assertEqual(
                idle.calls.by_path(("blink",)).definition, model.functions["Blink"].id
            )
            self.assertEqual(len(model.functions["Blink"].locations()), 3)
            self.assertEqual(len(model.motions["Blink"].presets), 2)
            with patch.object(
                s,
                "query",
                side_effect=zipzi.SdkFailure(
                    "RESOURCE_LIMIT", "Response exceeds its result bound"
                ),
            ) as query:
                with self.assertRaisesRegex(zipzi.SdkFailure, "offset 0"):
                    model.meshes
                self.assertEqual(
                    [c.args[0].limit for c in query.call_args_list],
                    [32, 16, 8, 4, 2, 1],
                )

    def test_function_capabilities_checked_before_edit(self):
        with self.factory() as runtime:
            caps = runtime.capabilities()
            self.assertCountEqual(
                [name for name in caps if name.startswith("function_")],
                [
                    "function_inspection",
                    "function_values",
                    "function_properties",
                    "function_table_readers",
                    "function_bone_channels",
                    "function_slot_color",
                    "function_expressions",
                    "function_solver",
                ],
            )
            session = runtime.sessions.create()
            scene(session)
            edit, *_ = listen(session)
            remaining = tuple(c for c in caps if c != "function_bone_channels")
            with session.draft() as draft:
                with patch.object(runtime, "capabilities", return_value=remaining):
                    with self.assertRaisesRegex(zipzi.SdkFailure, "function_bone_channels"):
                        edit.apply(draft)
                self.assertEqual(draft.source.sequence, 0)
                edit.apply(draft)
                self.assertEqual(draft.source.sequence, 1)
                draft.cancel()

    def test_animation_batch(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            m = scene(s)
            edit, fn, shot, strength, turn, blink = listen(s)
            with self.assertRaises(ValueError):
                shot.attachment(m.slots["Eyes"], {0: None})
            with self.assertRaises(ValueError):
                shot.bone(m.bones["Head"], v.BoneChannel.ROTATION, {0: 1, 91: 2})
            with self.assertRaises(ValueError):
                edit.call(fn, at="listen", inputs={})
            with self.assertRaises(ValueError):
                fn.input("turn")
            with self.assertRaises(ValueError):
                edit.drive_bone(scene(runtime.sessions.create()).bones["Head"], v.BoneChannel.ROTATION, None)
            with s.draft("listen", expected=m.version) as d:
                edit.apply(d)
                self.assertEqual(d.source.sequence, 1)
                with self.assertRaises(ValueError):
                    edit.apply(d)
                self.assertEqual(
                    set(
                        dict(d.model.functions.by_id(fn.id).detail()["scalar_outputs"])
                    ),
                    {"head", "neck", "strength"},
                )
                self.assertEqual(len(d.model.applications), 2)
                self.assertEqual(
                    len(d.model.motions.by_id(shot.id).tracks.by_id(blink.id).keys), 7
                )
            self.assertEqual(len(s.model.motions), 1)
            s.undo()
            self.assertFalse(s.model.motions)

    def test_parameter_steps(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            m = scene(s)
            slot = m.slots["Eyes"]
            edit = m.edit()
            p = edit.create_parameters(v.ParameterCreateSpec(
                name="Look", runtime_id="Look", minimum=-1, maximum=1, default_value=0
            ))["Look"]
            switch = edit.attachment(slot, p, {-1: None, 0.5: slot.placeholders["shut"]})
            order = edit.draw_order(slot, p, {-0.5: 3, 0.75: 9})
            edit.motion("Front", fps=30, end_frame=30).draw_order(slot, {0: 1, 15: 5})
            with s.draft() as draft:
                edit.apply(draft)
            for app in (switch, order):
                self.assertEqual(s.model.applications.by_id(app.id).target["key"]["kind"], "selection")

    def test_function_slot_color(self):
        from zipzi import animation as a
        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            slot = model.slots["Eyes"]
            edit = model.edit()
            p = edit.create_parameters(v.ParameterCreateSpec(
                name="Tint", runtime_id="Tint", minimum=0, maximum=1, default_value=0
            ))["Tint"]
            fn = edit.define("Tint", inputs={"u": a.axis(0, 1)})
            fn.export({"red": fn.curve("u", {0: 0.25, 1: 1}, unit=v.Unit.WEIGHT)})
            signal = edit.call(fn, at="tint", inputs={"u": p})["red"]
            edit.drive_slot_color(slot, v.SlotColorChannel.RED, signal)
            shot = edit.motion("Blue", fps=30, end_frame=30)
            shot.slot_color(slot, v.SlotColorChannel.BLUE, {0: 0.5})
            with s.draft() as d:
                edit.apply(d)
            model = s.model
            self.assertEqual(len(model.applications), 1)
            edit = model.edit()
            edit.drive_slot_color(model.slots["Eyes"], v.SlotColorChannel.RED, None)
            with s.draft() as d:
                edit.apply(d)
            self.assertFalse(s.model.applications)

    def test_function_mesh_properties(self):
        from zipzi import animation as a
        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = linked_sequence(s, animated=True)
            mesh = model.meshes["copy"]
            vertex = mesh.record().vertex_ids[0]
            edit = model.edit()
            p = edit.create_parameters(v.ParameterCreateSpec(
                name="Axis", runtime_id="Axis", minimum=-1, maximum=1, default_value=0
            ))["Axis"]
            fn = edit.define("Fade", inputs={"u": a.axis(-1, 1)})
            fn.export({"delta": fn.curve("u", {-1: 0, 1: -0.5}, unit=v.Unit.RATIO)})
            signal = edit.call(fn, at="fade", inputs={"u": p})["delta"]
            opacity = v.MeshAppearanceChannel.OPACITY
            ref = edit.drive_mesh_appearance(mesh, opacity, signal)
            shape = edit.deform(mesh, p, {-1: {}, 1: {vertex: v.Vec2(x=1, y=0)}})
            shot = edit.motion("Trial", fps=30, end_frame=30)
            shot.mesh_appearance(mesh, opacity, {0: 0, 15: -0.25})
            with self.assertRaises(ValueError):
                shot.mesh_appearance(mesh, opacity, {0: 0.5})
            with s.draft("Mesh", expected=model.version) as draft:
                edit.apply(draft)
            updated = s.model
            for app in (ref, shape):
                self.assertEqual(updated.applications.by_id(app.id).id, app.id)
            s.undo()

    def test_function_bone_components(self):
        from zipzi import animation as a
        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            head = model.bones["Head"]
            edit = model.edit()
            p = edit.create_parameters(v.ParameterCreateSpec(
                name="Axis", runtime_id="Axis", minimum=-1, maximum=1, default_value=0
            ))["Axis"]
            fn = edit.define("Pose", inputs={"u": a.axis(-1, 1)})
            fn.export({
                "move": fn.curve("u", {-1: 0, 1: 5}, unit=v.Unit.DISTANCE),
                "size": fn.curve("u", {-1: 1, 1: 2}, unit=v.Unit.RATIO),
                "turn": fn.curve("u", {-1: 0, 0: 10, 1: 0}, unit=v.Unit.DEGREES),
            })
            call = edit.call(fn, at="pose", inputs={"u": p})
            with self.assertRaises(ValueError):
                edit.drive_bone(head, v.BoneChannel.X, call["turn"])
            refs = {
                c: edit.drive_bone(head, c, call[port], weight=0.5)
                for c, port in [(v.BoneChannel.X, "move"), (v.BoneChannel.SCALE_X, "size"),
                                (v.BoneChannel.ROTATION, "turn")]
            }
            with s.draft("Pose", expected=model.version) as draft:
                edit.apply(draft)
            updated = s.model
            for c, ref in refs.items():
                app = updated.applications.by_id(ref.id)
                self.assertEqual(app.target["key"], {
                    "kind": "bone", "bone": head.id, "channel": c.value
                })
            s.undo()
            self.assertEqual(len(s.model.applications), 0)

    def test_animation_ports_and_scopes(self):
        from zipzi import animation as a

        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            edit = model.edit()
            spec = v.ParameterCreateSpec(
                name="X", runtime_id="X", minimum=-1, maximum=1, default_value=0
            )
            p = edit.create_parameters(spec)["X"]
            other = model.edit().create_parameters(spec)["X"]
            with self.assertRaises(ValueError):
                edit.create_parameters(spec)
            fn = edit.define(
                "ports",
                inputs={
                    "id": a.axis(-1, 1),
                    "inputs": v.DomainValue(unit=v.Unit.DEGREES),
                },
            )
            angle = fn.curve("id", {0: 0, 1: 10}, unit=v.Unit.DEGREES)
            with self.assertRaises(ValueError):
                fn.curve("inputs", {0: 1}, unit=v.Unit.DEGREES)
            with self.assertRaises(ValueError):
                angle + fn.input("id")
            fn.export({"x-y": angle + fn.input("inputs"), "id": fn.input("id")})
            literal = v.FunctionValueConstant(unit=v.Unit.DEGREES, value=1)
            with self.assertRaises(ValueError):
                edit.call(fn, at="one", inputs={"id": other, "inputs": literal})
            call = edit.call(fn, at="one", inputs={"id": p, "inputs": literal})
            with self.assertRaises(ValueError):
                edit.drive_bone(model.bones["Head"], v.BoneChannel.ROTATION, call["id"])
            edit.drive_bone(model.bones["Head"], v.BoneChannel.ROTATION, call["x-y"])
            shot = edit.motion("test", fps=24, end_frame=12)
            with self.assertRaises(ValueError):
                shot.parameter(p, {0: 2})
            with self.assertRaises(ValueError):
                shot.parameter(p, {1: 0, 1.000000001: 1})
            shot.parameter(p, {0: 0, 12: 1})
            shot.bone(model.bones["Neck"], v.BoneChannel.ROTATION, {0: 0, 6: 4})
            with s.draft() as d:
                edit.apply(d)
                with self.assertRaises(zipzi.SdkFailure):
                    model.edit().apply(d)
                self.assertEqual(d.source.sequence, 1)
                d.cancel()

    def test_copy_attachment_fractional_endpoint(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            edit = model.edit()
            source = edit.motion("Source", fps=30, end_frame=30)
            eyes = model.slots["Eyes"]
            source.attachment(eyes, {0.27: eyes.placeholders["shut"], 5.5: None})
            with s.draft() as d:
                edit.apply(d)
            model = s.model
            (track,) = model.motions["Source"].tracks
            edit = model.edit()
            copies = [
                (30, 0, 5.5, 0, 5.5),
                (24, 0.5, 5.5, 3, 7),
                (30, 0, 0.27, 0, 0.27),
            ]
            for fps, start, stop, at, end in copies:
                dest = edit.motion(str(end), fps=fps, end_frame=end)
                with self.assertRaisesRegex(ValueError, "Copy interval"):
                    dest.copy_attachment(
                        track, source_frames=(start, stop + 0.001), at=at
                    )
                dest.copy_attachment(track, source_frames=(start, stop), at=at)
            with s.draft() as d:
                edit.apply(d)
            model = s.model
            (track,) = model.motions["Source"].tracks
            for _, _, stop, at, end in copies:
                (copy,) = model.motions[str(end)].tracks
                self.assertIsNotNone(copy.keys.at_frame(at).placeholder_id)
                self.assertEqual(
                    copy.keys.at_frame(end).placeholder_id,
                    track.keys.at_frame(stop).placeholder_id,
                )

    def test_animation_retime(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            with s.open(SMILE) as job:
                job.wait()
            m = s.model
            src = m.motions["Blink"]
            e = m.edit()
            pair = e.motion("Two", fps=24, end_frame=24)
            eye = src.presets.for_parameter(m.parameters.by_runtime_id("EyeOpen"))
            lid = src.presets.for_bone(m.bones["Lid"], v.BoneChannel.ROTATION)
            for at, t, p in (("eye", 12, eye), ("lid", 14, lid)):
                c = pair.call(src, at=at, frames={0: 0, t: 10, 24: 0})
                c.apply_presets(p)
                with self.assertRaises(ValueError):
                    c.apply_presets(p)
            with s.draft() as d:
                e.apply(d)
            m = s.model
            calls = m.motions.by_id(pair.id).calls
            pose = m.motions["Two"].at(12)
            eye = m.parameters.by_runtime_id("EyeOpen")
            lid = m.bones["Lid"]
            (only_eye,) = pose.only(calls.by_path(("eye",))).sample(bones=[lid])
            (only_lid,) = pose.exclude(calls.by_path(("eye",))).sample(bones=[lid])
            self.assertEqual(only_eye.parameters[eye.id], 0)
            self.assertEqual(
                only_eye.bones[lid.id].local_before_constraints.rotation, 0
            )
            self.assertEqual(only_lid.parameters[eye.id], 1)
            self.assertAlmostEqual(
                only_lid.bones[lid.id].local_before_constraints.rotation, 15.428572, 4
            )
            (trace,) = pose.explain(eye)
            self.assertAlmostEqual(trace.contributions[0].local_time, 10 / 30, 5)
            key = calls.by_path(("eye",)).clock.keys.at_frame(12)
            self.assertEqual(key.source_frame, 10)
            e = m.edit()
            e.set_clock_key(key, source_frame=0)
            with self.assertRaises(ValueError):
                e.set_clock_key(key, source_frame=1)
            with s.draft() as d:
                e.apply(d)
            calls = s.model.motions["Two"].calls
            self.assertEqual(
                calls.by_path(("eye",)).clock.keys.by_id(key.id).source_frame, 0
            )
            self.assertEqual(
                calls.by_path(("lid",)).clock.keys.at_frame(14).source_frame, 10
            )

    def test_animation_modify(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            scene(s)
            e, fn, shot, strength, turn, blink = listen(s)
            with s.draft() as d:
                e.apply(d)
            m = s.model
            tracks = m.motions.by_id(shot.id).tracks
            e = m.edit()
            e.set_weight(next(iter(m.applications)), 0.5)
            key = tracks.by_id(strength.id).keys.at_frame(0)
            e.set_key(key, value=0.4)
            blink = tracks.by_id(blink.id)
            k = blink.keys.at_frame(30)
            e.set_attachment(k, None)
            copy = e.motion("Copy", fps=24, end_frame=60)
            with self.assertRaises(ValueError):
                copy.copy_attachment(blink, source_frames=(28, 35), at=59)
            ref = copy.copy_attachment(blink, source_frames=(28, 35), at=28)
            with s.draft() as d:
                e.apply(d)
            tracks = s.model.motions.by_id(shot.id).tracks
            self.assertAlmostEqual(
                tracks.by_id(strength.id).keys.by_id(key.id).value, 0.4
            )
            self.assertIsNone(tracks.by_id(blink.id).keys.by_id(k.id).placeholder_id)
            keys = s.model.motions["Copy"].tracks.by_id(ref.id).keys
            self.assertEqual(
                keys.at_frame(28.8).placeholder_id,
                s.model.slots["Eyes"].placeholders["low"].id,
            )
            self.assertNotEqual(keys.at_frame(29.6).id, k.id)

    def test_animation_split(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            e = s.model.edit()
            p = e.create_parameters(
                v.ParameterCreateSpec(
                    name="X", runtime_id="X", minimum=0, maximum=1, default_value=0
                )
            )["X"]
            a, b = [
                e.motion(name, fps=30, end_frame=30).parameter(p, {0: 0.8, 10: 0.5})
                for name in ("A", "B")
            ]
            with s.draft() as d:
                e.apply(d)
                d.apply(
                    v.CommandMotionCurve(
                        clip=b.motion_id,
                        edit=v.MotionCurveEditShare(track=b.id, source_track=a.id),
                    )
                )

            def first(t):
                return (
                    s.model.motions.by_id(t.motion_id)
                    .tracks.by_id(t.id)
                    .keys.at_frame(0)
                )

            k = first(b)
            e = s.model.edit()
            with self.assertRaises(ValueError):
                e.set_key(k, value=0.4)
            e.set_key(k, value=0.4, make_independent=True)
            with s.draft() as d:
                e.apply(d)
            self.assertEqual(first(b).id, k.id)
            self.assertAlmostEqual(first(a).value, 0.8)
            self.assertAlmostEqual(first(b).value, 0.4)

    def test_animation_frames(self):
        from tempfile import TemporaryDirectory

        with TemporaryDirectory() as directory, self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            e = model.edit()
            idle = e.motion("idle", fps=30, end_frame=180)
            idle.bone(model.bones["Head"], v.BoneChannel.ROTATION, {0: 0, 180: 5})
            with s.draft() as d:
                e.apply(d)
            original = (
                s.model.motions["idle"]
                .at(range(181))
                .sample(bones=None, drawables=True)
            )
            e, fn, shot, strength, turn, blink = listen(s)

            def frames(m):
                return m.motions.by_id(shot.id).at(range(91)).sample(bones=None)

            with s.draft() as d:
                e.apply(d)
                before = frames(d.model)
            m = s.model
            head = m.bones["Head"]
            eyes = m.slots["Eyes"]
            self.assertAlmostEqual(
                before[30].bones[head.id].local_before_constraints.rotation,
                5.4751,
                places=4,
            )
            self.assertEqual(
                before[30].slots[eyes.id].placeholder_id, eyes.placeholders["shut"].id
            )
            self.assertIsNone(before[30].slots[eyes.id].member_id)
            pose = m.motions.by_id(shot.id).at([30, 28, 30, 120])
            a, b, c, z = pose.sample(bones=[head])
            self.assertEqual(z.local_time, 3)
            self.assertIsNone(a.compare(c, fields=("bones", "slots")))
            self.assertEqual(
                a.compare(b, fields=("bones", "slots")).path[-1], "rotation"
            )
            with self.assertRaises(ValueError):
                a.compare(c, fields=("drawables",))
            if "gpu_observation" not in runtime.capabilities():
                with self.assertRaisesRegex(zipzi.SdkFailure, "gpu_observation"):
                    pose.observe(
                        v.ObservationView(width=64, height=64, roi=(-1, -1, 2, 2))
                    )
            path = Path(directory) / "test.zipzi"
            with s.save(path) as job:
                job.wait()
            with s.open(path) as job:
                job.wait()
            m = s.model
            with self.assertRaisesRegex(zipzi.SdkFailure, "STALE_SOURCE"):
                pose.sample()
            for i, (a, b) in enumerate(zip(before, frames(m), strict=True)):
                self.assertEqual(b.stamp.index, i)
                self.assertIsNone(a.compare(b, fields=("bones", "slots", "parameters")))
            for a, b in zip(
                original,
                m.motions["idle"].at(range(181)).sample(bones=None, drawables=True),
                strict=True,
            ):
                self.assertIsNone(a.compare(b, fields=("bones", "slots", "drawables")))

    def test_full_clip_without_sequence_results(self):
        from zipzi._bulk import read_all

        def legacy_result(blob):
            payload = json.loads(read_all(blob))
            for row in payload["frames"]:
                del row["sequences"]
            return json.dumps(payload).encode()

        with self.factory() as runtime:
            s = runtime.sessions.create()
            with s.open(SMILE) as job:
                job.wait()
            pose = s.model.motions["Blink"].at(0)
            (current,) = pose.sample()
            self.assertIsNone(current.compare(current, fields=["sequences"]))
            with (
                patch.object(runtime, "capabilities", return_value=("clip_samples",)),
                patch("zipzi.animation._pose.read_all", side_effect=legacy_result),
            ):
                (legacy,) = pose.sample()
            self.assertEqual(legacy.sequences, {})
            self.assertIsNone(legacy.compare(current, fields=["slots", "parameters"]))
            with self.assertRaisesRegex(ValueError, "collected"):
                legacy.compare(current, fields=["sequences"])

    def test_linked_sequence_traces_source_key(self):

        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = linked_sequence(s, animated=True)
            mesh = model.meshes["copy"]
            clip = model.motions["seq"]
            (track,) = clip.tracks
            self.assertEqual(mesh.sequence_source_id, track.target_id)
            self.assertEqual(mesh.sequence_frame_count, 1)
            preset = clip.presets.for_sequence(mesh)
            self.assertEqual(preset.sequence_mesh_id, track.target_id)
            edit = model.edit()
            parent = edit.motion("Parent", fps=30, end_frame=30)
            parent.call(clip, at="blink", frames={0: 0, 30: clip.fps}).apply_presets(preset)
            with s.draft() as d:
                edit.apply(d)
                (result,) = d.model.motions["Parent"].at(15).sample()
                self.assertEqual(result.sequences[track.target_id].frame, 1)
                self.assertEqual(result.sequences[mesh.id].frame, 0)
                d.cancel()
            rows = s.query(
                v.QueryFunctionSources(object=mesh.id), source=model.source
            ).value
            self.assertIn(track.id, [r["record"] for r in rows])
            pose = clip.at(0.5 * clip.fps)
            (linked,) = pose.explain(mesh)
            (source,) = pose.explain(model.meshes.by_id(track.target_id))
            self.assertEqual(linked.result.source, track.target_id)
            self.assertFalse(linked.result.setup)
            self.assertEqual((source.result.frame, linked.result.frame), (1, 0))
            (write,) = [c for c in linked.contributions if c.discrete]
            (original,) = [c for c in source.contributions if c.discrete]
            self.assertEqual(write, original)
            self.assertEqual(write.record_id, track.id)
            (excluded,) = pose.exclude(track).explain(mesh)
            self.assertTrue(excluded.result.setup)
            self.assertFalse(any(c.discrete for c in excluded.contributions))

    def test_animation_selection(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            scene(s)
            edit, fn, shot, strength, turn, blink = listen(s)
            with s.draft() as d:
                edit.apply(d)
            m = s.model
            before = s.info()
            motion = m.motions.by_id(shot.id)
            head = m.bones["Head"]
            eyes = m.slots["Eyes"]
            closed = eyes.placeholders["shut"].id
            tracks = motion.tracks
            t, a, b = [tracks.by_id(x.id) for x in (turn, strength, blink)]
            pose = motion.at(30)
            for p, angle, shut, x, y in (
                (pose.only(), 0, False, 0, 0),
                (pose.only(t), 0, False, 0.98473, 0),
                (pose.only(t, a), 5.4751, False, 0.98473, 0.8),
                (pose.only(b), 0, True, 0, 0),
                (pose.exclude(b), 5.4751, False, 0.98473, 0.8),
                (pose.exclude(t), 0, True, 0, 0.8),
                (pose, 5.4751, True, 0.98473, 0.8),
            ):
                (f,) = p.sample(bones=[head])
                self.assertAlmostEqual(
                    f.bones[head.id].local_before_constraints.rotation, angle, 4
                )
                self.assertEqual(f.slots[eyes.id].placeholder_id == closed, shut)
                self.assertAlmostEqual(f.parameters[t.curve_target.key.parameter], x, 4)
                self.assertAlmostEqual(f.parameters[a.curve_target.key.parameter], y, 4)
                (trace,) = p.explain(head)
                self.assertEqual(trace.result, f.bones[head.id])
                self.assertEqual(trace.stamp, f.stamp)
            (trace,) = pose.only(t).explain(head)
            (bone,) = [c for c in trace.contributions if c.kind == "bone"]
            self.assertEqual(bone.reason, "zero_weight")
            self.assertEqual({r.source for r in bone.reads}, {"motion", "default"})
            self.assertIn("excluded", [c.reason for c in trace.contributions])
            with self.assertRaises(ValueError):
                pose.only(t, t)
            with self.assertRaises(ValueError):
                pose.only(t).exclude(b)
            with patch.object(runtime, "capabilities", return_value=()):
                with self.assertRaisesRegex(zipzi.SdkFailure, "clip_trace_v1"):
                    pose.explain(head)
                with self.assertRaisesRegex(zipzi.SdkFailure, "clip_selection_v1"):
                    pose.only(t).sample()
                self.assertEqual(len(pose.sample()), 1)
            self.assertEqual(s.info(), before)
            self.assertFalse(s.events(m.version))
            from dataclasses import replace

            with self.assertRaisesRegex(zipzi.SdkFailure, "Unknown tracks"):
                pose.only(replace(t, id="unknown")).sample()
            if "gpu_observation" in runtime.capabilities():
                view = v.ObservationView(width=64, height=64, roi=(-2, -2, 2, 2))
                (image,) = pose.only(t).observe(view)
                (empty,) = pose.only().observe(view)
                self.assertEqual(image.packet[1], empty.packet[1])
                self.assertEqual(image.stamp, trace.stamp)

    def test_animation_nested_switch(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            m = scene(s)
            e = m.edit()
            slot = m.slots["Eyes"]
            source = e.motion("switch", fps=30, end_frame=30)
            source.attachment(slot, {5: None, 9: slot.placeholders["shut"]})
            source.bone(m.bones["Head"], v.BoneChannel.ROTATION, {5: 12})
            with s.draft() as d:
                e.apply(d)
            m = s.model
            src = m.motions["switch"]
            e = m.edit()
            outer = e.motion("parent", fps=24, end_frame=24)
            call = outer.call(src, at="child", frames={0: 0, 8: 8, 12: 8, 24: 30})
            call.apply_presets(*src.presets)
            with s.draft() as d:
                e.apply(d)
            m = s.model
            outer = m.motions["parent"]
            pose = outer.at([0, 8, 12, 24])
            child = outer.calls.by_path(("child",))
            frames = pose.only(child).sample()
            self.assertEqual(
                [x.slots[slot.id].placeholder_id for x in frames],
                [
                    slot.placeholders["Eyes"].id,
                    None,
                    None,
                    slot.placeholders["shut"].id,
                ],
            )
            self.assertTrue(
                all(
                    x.slots[slot.id].placeholder_id == slot.placeholders["Eyes"].id
                    for x in pose.exclude(child).sample()
                )
            )
            first, *later = pose.only(child).explain(m.bones["Head"])
            self.assertEqual(first.contributions[0].reason, "inactive")
            self.assertEqual(later[0].result.local_before_constraints.rotation, 12)

    def test_animation_overwrite(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            edit, fn, shot, strength, turn, blink = listen(s)
            call = edit.call(
                fn,
                at="second",
                inputs={
                    "turn": v.FunctionValueConstant(unit=v.Unit.CONTROL, value=-1),
                    "amount": v.FunctionValueConstant(unit=v.Unit.CONTROL, value=1),
                },
            )
            edit.drive_bone(model.bones["Head"], v.BoneChannel.ROTATION, call["head"])
            with s.draft() as d:
                edit.apply(d)
            m = s.model
            (trace,) = m.motions.by_id(shot.id).at(30).explain(m.bones["Head"])
            a, b = [x for x in trace.contributions if x.kind == "bone"]
            self.assertEqual(a.reason, "overridden")
            self.assertAlmostEqual(b.after, -6.95, 4)
            self.assertAlmostEqual(a.after, b.before, 4)

    def test_animation_guards_and_paging(self):
        from dataclasses import replace

        with self.factory() as runtime:
            s = runtime.sessions.create()
            m = scene(s)
            e = m.edit()
            spec = v.ParameterCreateSpec(
                name="Same", runtime_id="one", minimum=0, maximum=1, default_value=0
            )
            e.create_parameters(spec, replace(spec, runtime_id="two"))
            shot = e.motion("Test", fps=30, end_frame=20)
            head = m.bones["Head"]
            slot = m.slots["Eyes"]
            with self.assertRaises(ValueError):
                shot.attachment(slot, {1: m.slots["Mouth"].placeholders["Mouth"]})
            shot.attachment(slot, {5: None, 10: slot.placeholders["shut"]})
            shot.bone(head, v.BoneChannel.ROTATION, {0: 0, 5: 10, 10: 20})
            with s.draft() as d:
                e.apply(d)
                candidate = d.model
                with self.assertRaisesRegex(LookupError, "2 matches"):
                    candidate.parameters["Same"]
                self.assertEqual(len(candidate.parameters.match("S*")), 2)
                self.assertFalse(candidate.parameters.match("s*"))
                with self.assertRaises(ValueError):
                    candidate.motions["Test"].at(0).sample(bones=[head])
            m = s.model
            motion = m.motions["Test"]
            tracks = motion.tracks
            (bone,) = [t for t in tracks.filter(kind=v.MotionTrackKind.NUMERIC) if isinstance(t.channel, v.ChannelBone)]
            (switch,) = tracks.filter(kind=v.MotionTrackKind.ATTACHMENT)
            k = bone.keys.at_frame(5)
            e = m.edit()
            for f in [0, -1, 10, 11, 30]:
                with self.assertRaises(ValueError):
                    e.set_key(k, value=5, frame=f)
            with self.assertRaises(ValueError):
                e.set_attachment(replace(switch.keys.at_frame(5), id="missing"), None)
            e.set_key(k, value=5, frame=6.5)
            for start in (0, 7):
                copy = e.motion(str(start), fps=60, end_frame=30)
                copy.copy_attachment(switch, source_frames=(start, 10), at=0)
            with s.draft() as d:
                e.apply(d)
                for start, expected in ((0, slot.placeholders["Eyes"].id), (7, None)):
                    (frame,) = d.model.motions[str(start)].at(0).sample()
                    self.assertEqual(frame.slots[slot.id].placeholder_id, expected)
                moved = d.model.motions["Test"].tracks.by_id(bone.id).keys.at_frame(6.5)
                self.assertEqual((moved.id, moved.value), (k.id, 5))
                d.cancel()
            with patch.object(
                s, "query", side_effect=zipzi.SdkFailure("RESOURCE_LIMIT", "Busy")
            ) as query:
                with self.assertRaisesRegex(zipzi.SdkFailure, "Busy"):
                    m.parameters
                self.assertEqual(query.call_count, 1)
            real = s.samples

            def small(request, *, source):
                self.assertEqual(source, m.source)
                if len(request.input.times) > 2:
                    raise zipzi.SdkFailure(
                        "RESULT_LIMIT", "Task result exceeds admitted bytes"
                    )
                return real(request, source=source)

            with patch.object(s, "samples", side_effect=small):
                frames = motion.at([10, 0, 10, 5, 4]).sample()
                self.assertEqual([f.stamp.frame for f in frames], [10, 0, 10, 5, 4])
