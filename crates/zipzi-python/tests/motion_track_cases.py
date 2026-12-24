"""Track admission and atomic failure through both installed SDK transports."""

from dataclasses import replace
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4
from zipfile import ZipFile

import zipzi
from zipzi import values as v

FIXTURES = Path(__file__).resolve().parents[3] / "fixtures"


def uid():
    return str(uuid4())


def graph_reader_project(path, *, same_call=False):
    # Idle and Happy share a leaf. Make Happy's use an ordinary graph call
    # with its own export and application, outside the direct track map.
    with ZipFile(FIXTURES / "function/calls/cat-v53.zipzi") as archive:
        files = {name: archive.read(name) for name in archive.namelist()}
    project = json.loads(files["project.json"])
    doc = project["document"]
    happy = next(i for i, p in doc["motion_properties"].items() if p["name"] == "Happy")
    graph = doc["function_graph"]
    instance = graph["instances"][happy]
    root = graph["functions"][instance["function_id"]]
    call = root["calls"][0]
    del doc["motion_properties"][happy]["track_properties"][call["id"]]
    call["id"] = root["outputs"][0]["call_id"] = "reader"
    root["outputs"][0]["id"] = instance["applications"][0]["output_id"] = "result"
    instance["applications"][0]["id"] = "external-application"
    leaf = call["function_id"]
    if same_call:
        # One call with two exports. Giving Idle a fresh leaf would still
        # change both outputs, so this case cannot use an independent edit.
        graph["functions"]["other"] = graph["functions"][leaf]
        call["function_id"] = "other"
        idle = next(i for i, p in doc["motion_properties"].items() if p["name"] == "Idle")
        instance = graph["instances"][idle]
        root = graph["functions"][instance["function_id"]]
        root["outputs"].append(dict(root["outputs"][0], id="extra"))
        drivers = graph["instances"][doc["character_instance"]]["drivers"]
        smile = next(i for i, d in drivers.items() if d["runtime_id"] == "Smile")
        target = instance["applications"][0]["target"]
        instance["applications"].append(dict(
            id="extra-app", output_id="extra", target=dict(target, key=dict(target["key"], parameter=smile)),
        ))
    files["project.json"] = json.dumps(project, separators=(",", ":")).encode()
    header = json.loads(files["format.json"])
    header["document_sha256"] = hashlib.sha256(files["project.json"]).hexdigest()
    files["format.json"] = json.dumps(header).encode()
    with ZipFile(path, "w") as archive:
        for name, data in files.items():
            archive.writestr(name, data)
    return leaf


def tracks(clip, *changes, sharing=v.TrackSharing.REJECT):
    return v.CommandMotionTracks(clip=clip, changes=changes, sharing=sharing)


def replacement(track, **kwargs):
    return v.TrackChangeReplaceContent(track=track.id, content=replace(track.content, **kwargs))


def curve(clip, edit):
    return v.CommandMotionCurve(clip=clip, edit=edit)


def read(session, clip):
    address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip)
    record, = session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)
    return record


def import_spine(session, filename):
    with session.import_project(FIXTURES / "spine_compat/dating" / filename, v.ImportFormat.SPINE) as job:
        job.wait()
    return session.model


class MotionTrackCases:
    def test_deform_progress_uses_numeric_segments_without_editable_key_ids(self):
        with self.factory() as runtime, TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            clip_id = model.motions["shift"].id

            def progress():
                return next(
                    key.interpolation
                    for track in read(session, clip_id).tracks
                    if isinstance(track.content, (v.TrackContentSourceDeform, v.TrackContentMeshDeform))
                    for key in track.content.keys if key.interpolation is not None
                )

            original = progress()
            segment, = original.segments
            self.assertEqual(segment.end.id, "")
            self.assertIsInstance(segment.curve, v.MotionCurveUniformCubic)
            path = Path(folder) / "progress.zipzi"
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            self.assertEqual(progress(), original)

    def test_same_native_cubic_on_parameter_and_bone(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            edit = model.edit()
            param = edit.create_parameters(v.ParameterCreateSpec(
                runtime_id="p", name="p", minimum=0, maximum=1, default_value=0,
            ))["p"]
            shot = edit.motion("Cubic", fps=24, end_frame=24)
            shot.parameter(param, {0: 0, 24: 1})
            shot.bone(model.bones["root"], v.BoneChannel.ROTATION, {0: 0, 24: 1})
            with session.draft("Create") as draft:
                edit.apply(draft)
            before = read(session, shot.id)
            cubic = v.MotionCurveBezier(
                control1=v.MotionPoint(time=1 / 3, value=0),
                control2=v.MotionPoint(time=2 / 3, value=1),
            )
            changes = [replacement(t, segments=(replace(t.content.segments[0], curve=cubic),))
                       for t in before.tracks]
            with session.draft("Shape both curves") as draft:
                draft.apply(tracks(shot.id, *changes))
            m = session.model
            root = m.bones["root"]
            parameter = m.parameters.by_runtime_id("p")
            motion = m.motions.by_id(shot.id)
            for t in motion.tracks:
                self.assertEqual(t.kind, v.MotionTrackKind.NUMERIC)
            frames = motion.at([6, 18]).sample(bones=[root])
            for frame, expected in zip(frames, (0.15625, 0.84375), strict=True):
                self.assertAlmostEqual(frame.parameters[parameter.id], expected, 5)
                self.assertAlmostEqual(frame.bones[root.id].local_before_constraints.rotation, expected, 5)
            session.undo()
            self.assertEqual(read(session, shot.id), before)

    def test_mixed_bone_intervals_roundtrip_and_undo(self):
        with self.factory() as runtime, TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            edit = model.edit()
            parameter = edit.create_parameters(v.ParameterCreateSpec(
                runtime_id="match", name="match", minimum=0, maximum=1, default_value=0,
            ))["match"]
            shot = edit.motion("Mixed", fps=24, end_frame=48)
            param = shot.parameter(parameter, {0: 0, 24: 1})
            bone = shot.bone(model.bones["root"], v.BoneChannel.ROTATION, {0: 0, 24: 1, 48: 2})
            with session.draft("Create keys") as draft:
                edit.apply(draft)
            before = read(session, shot.id)
            by_id = {t.id: t for t in before.tracks}
            track, reference = by_id[bone.id], by_id[param.id]
            first, second = track.content.segments
            native = v.MotionCurveBezier(
                control1=v.MotionPoint(time=1 / 3, value=0),
                control2=v.MotionPoint(time=2 / 3, value=1),
            )
            imported = v.MotionCurveUniformCubic(
                control1=v.MotionPoint(time=4 / 3, value=1),
                control2=v.MotionPoint(time=5 / 3, value=2),
            )
            change = replacement(track, segments=(
                replace(first, curve=replace(native, control1=v.MotionPoint(time=1 / 3, value=0.25))),
                replace(second, curve=imported),
            ))
            match = replacement(reference, segments=(replace(reference.content.segments[0], curve=native),))
            with session.draft("Mix intervals") as draft:
                draft.apply(tracks(shot.id, change, match))
            mixed = read(session, shot.id)
            last = next(t for t in mixed.tracks if t.id == track.id).content.segments[-1]
            root_id = session.model.bones["root"].id
            with session.draft("Edit only the first segment and split it") as draft:
                draft.apply(
                    curve(shot.id, v.MotionCurveEditBezierHandle(
                        end=v.MotionKeyRef(track_id=track.id, key_id=first.end.id),
                        handle=v.MotionBezierHandle.CONTROL1, point=native.control1,
                    )),
                    curve(shot.id, v.MotionCurveEditWriteBoneKey(
                        bone=root_id, channel=v.BoneChannel.ROTATION,
                        track_id=track.id, key_id=uid(), time=0.5,
                    )),
                )
            result = read(session, shot.id)
            segments = next(t for t in result.tracks if t.id == track.id).content.segments
            self.assertEqual(len(segments), 3)
            self.assertEqual(segments[-1], last)
            session.undo()
            self.assertEqual(read(session, shot.id), mixed)
            session.redo()
            self.assertEqual(read(session, shot.id), result)
            path = Path(folder) / "mixed.zipzi"
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            self.assertEqual(read(session, shot.id), result)
            model = session.model
            root = model.bones["root"]
            frames = model.motions.by_id(shot.id).at([6, 12, 18, 24, 30, 42]).sample(bones=[root])
            for frame, expected in zip(frames, (0.15625, 0.5, 0.84375, 1, 1.16, 1.84), strict=True):
                self.assertAlmostEqual(frame.bones[root.id].local_before_constraints.rotation, expected, 5)
                self.assertAlmostEqual(frame.parameters[parameter.id], min(expected, 1), 5)

    def test_numeric_activation_roundtrip(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            edit = model.edit()
            shot = edit.motion("Activation", fps=30, end_frame=30)
            shot.bone(model.bones["root"], v.BoneChannel.ROTATION, {6: 2, 30: 3})
            with session.draft("Create") as draft:
                edit.apply(draft)

            def first_rotation():
                m = session.model
                root = m.bones["root"]
                frame, = m.motions.by_id(shot.id).at(0).sample(bones=[root])
                return frame.bones[root.id].local_before_constraints.rotation

            self.assertEqual(first_rotation(), 0)
            track, = read(session, shot.id).tracks
            self.assertEqual(track.content.before_first, v.BeforeFirst.INACTIVE)
            change = replacement(track, before_first=v.BeforeFirst.EVALUATE)
            with session.draft("Activate") as draft:
                draft.apply(tracks(shot.id, change))
            updated, = read(session, shot.id).tracks
            self.assertEqual(updated, replace(track, content=change.content))
            self.assertEqual(first_rotation(), 2)
            session.undo()
            self.assertEqual(first_rotation(), 0)
            self.assertEqual(read(session, shot.id).tracks, (track,))

    def assert_rejected(self, session, code, *commands):
        version = session.model.version
        with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
            draft.apply(*commands)
        self.assertEqual(failure.exception.code, code)
        self.assertEqual(session.model.version, version)

    def test_graph_reader_sharing_for_replacements_and_patches(self):
        with self.factory() as runtime, TemporaryDirectory() as folder:
            path = Path(folder) / "reader.zipzi"
            leaf = graph_reader_project(path)
            session = runtime.sessions.create()
            with session.open(path) as job:
                job.wait()
            motion = session.model.motions["Idle"]
            track, = motion.track_data(motion.tracks)
            key = track.content.initial
            self.assertEqual(len(session.model._pages(v.QueryFunctionLocations, definition=leaf)), 2)
            change = replacement(track, initial=replace(key, value=0.25))
            patch = v.TrackChangePatch(edit=v.MotionCurveEditMoveKeys(value=(
                v.MotionKeyMove(key=v.MotionKeyRef(track_id=track.id, key_id=key.id),
                                point=v.MotionPoint(time=key.time, value=0.25)),
            )))
            for write in (change, patch):
                self.assert_rejected(session, "SHARED_MOTION_TRACK", tracks(motion.id, write))
                with session.draft("Split only Idle") as draft:
                    draft.apply(tracks(motion.id, write, sharing=v.TrackSharing.INDEPENDENT))
                self.assertEqual(read(session, motion.id).tracks[0].content.initial, replace(key, value=0.25))
                self.assertEqual(session.model._detail(leaf)["body"]["initial"]["value"], key.value)
                session.undo()
                self.assertEqual(read(session, motion.id).tracks, (track,))
            model = session.model
            direct, = model.motions["Idle"].tracks
            edit = model.edit()
            edit.set_key(direct.keys.at_frame(0), value=0.5, make_independent=True)
            with session.draft("Split through set_key") as draft:
                edit.apply(draft)
            self.assertEqual(read(session, motion.id).tracks[0].content.initial.value, 0.5)
            self.assertEqual(session.model._detail(leaf)["body"]["initial"]["value"], key.value)
            session.undo()
            with session.draft("Edit both uses") as draft:
                draft.apply(tracks(motion.id, change, sharing=v.TrackSharing.LINKED))
            self.assertEqual(session.model._detail(leaf)["body"]["initial"]["value"], 0.25)

    def test_extra_export_cannot_be_isolated_by_copying_the_definition(self):
        with self.factory() as runtime, TemporaryDirectory() as folder:
            path = Path(folder) / "extra.zipzi"
            leaf = graph_reader_project(path, same_call=True)
            session = runtime.sessions.create()
            with session.open(path) as job:
                job.wait()
            model = session.model
            motion = model.motions["Idle"]
            track, = motion.track_data(motion.tracks)
            self.assertEqual(len(model._pages(v.QueryFunctionLocations, definition=leaf)), 1)
            address = v.FunctionCallAddressPath(instance=motion.id, path=(track.id,))
            self.assertEqual(len(model._pages(v.QueryFunctionCall, address=address)), 2)
            change = replacement(track, initial=replace(track.content.initial, value=0.25))
            self.assert_rejected(session, "SHARED_MOTION_TRACK", tracks(motion.id, change))
            self.assert_rejected(session, "SHARED_FUNCTION_SOURCE", tracks(
                motion.id, change, sharing=v.TrackSharing.INDEPENDENT,
            ))
            self.assertEqual(read(session, motion.id).tracks, (track,))

    def test_target_locks_cover_key_track_and_clip_writes(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            constraint, = session.query(v.QueryCollection(
                kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=16,
            )).records(v.RigConstraint)
            slot = model.slots["empty"]
            edit = model.edit()
            shot = edit.motion("Locked targets", fps=30, end_frame=30)
            shot.slot_color(slot, v.SlotColorChannel.ALPHA, {0: 1, 30: 0.5})
            with session.draft("Create and lock") as draft:
                edit.apply(draft)
                draft.apply(curve(shot.id, v.MotionCurveEditWriteConstraintKey(
                    constraint=constraint.id, channel=v.ConstraintChannel.DAMPING,
                    track_id=uid(), key_id=uid(), time=0, value=0.5,
                )), v.CommandEditorState(value=v.EditorState(objects={
                    i: v.ObjectEditorState(locked=True) for i in (slot.id, constraint.id)
                })))
            before = read(session, shot.id)
            self.assertEqual(len(before.tracks), 2)
            for track in before.tracks:
                model = session.model
                direct = model.motions.by_id(shot.id).tracks.by_id(track.id)
                edit = model.edit()
                edit.set_key(direct.keys.at_frame(0), value=0.25)
                with self.assertRaisesRegex(zipzi.SdkFailure, "OBJECT_LOCKED"), session.draft() as draft:
                    edit.apply(draft)
                changed = replacement(track, initial=replace(track.content.initial, value=0.25))
                for command in (
                    tracks(shot.id, changed),
                    tracks(shot.id, v.TrackChangeDelete(track=track.id)),
                    v.CommandMotion(edit=v.MotionEditDeleteTracks(ids=(track.id,))),
                    v.CommandPutMotion(value=replace(before, tracks=tuple(
                        replace(t, content=changed.content) if t == track else t for t in before.tracks
                    ))),
                ):
                    self.assert_rejected(session, "OBJECT_LOCKED", command)
            self.assertEqual(read(session, shot.id), before)

    def test_group_reports_track_id_conflict_before_later_missing_track(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            root = model.bones["root"]
            edit = model.edit()
            shot = edit.motion("Track IDs", fps=30, end_frame=30)
            with session.draft("Create") as draft:
                edit.apply(draft)
            conflict = curve(shot.id, v.MotionCurveEditWriteBoneKey(
                bone=root.id, channel=v.BoneChannel.X, track_id=root.id, key_id=uid(), time=0, value=1,
            ))
            missing = curve(shot.id, v.MotionCurveEditInsertKey(
                track=uid(), id=uid(), time=0.75, value=0.25,
            ))
            for commands in ((conflict,), (conflict, missing)):
                self.assert_rejected(session, "DUPLICATE_ID", *commands)

    def test_key_ranges_match_across_create_patch_and_replace(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = import_spine(session, "timed-tracks.json")
            edit = model.edit()
            param = edit.create_parameters(v.ParameterCreateSpec(
                runtime_id="p", name="p", minimum=0, maximum=1, default_value=0,
            ))["p"]
            shot = edit.motion("Bounds", fps=30, end_frame=30)
            shot.parameter(param, {0: 0, 30: 1})
            shot.bone(model.bones["root"], v.BoneChannel.X, {0: 0, 30: 3})
            with session.draft("Two tracks") as draft:
                edit.apply(draft)
            before = read(session, shot.id)
            parameter, bone = before.tracks
            model = session.model
            edit = model.edit()
            direct = model.motions.by_id(shot.id).tracks.by_id(parameter.id)
            edit.set_key(direct.keys.at_frame(0), value=7)
            with self.assertRaisesRegex(zipzi.SdkFailure, "MOTION_VALUE_OUT_OF_RANGE"), session.draft() as draft:
                edit.apply(draft)
            for track, field, value, code in (
                (parameter, "value", 7, "MOTION_VALUE_OUT_OF_RANGE"),
                (parameter, "time", 1.01, "INVALID_MOTION_KEY_TIME"),
                (bone, "time", 7, "INVALID_MOTION_KEY_TIME"),
            ):
                segment, = track.content.segments
                end = replace(segment.end, **{field: value})
                patch = v.MotionCurveEditMoveKeys(value=(v.MotionKeyMove(
                    key=v.MotionKeyRef(track_id=track.id, key_id=end.id),
                    point=v.MotionPoint(time=end.time, value=end.value),
                ),))
                change = replacement(track, segments=(replace(segment, end=end),))
                put = replace(before, tracks=tuple(
                    replace(t, content=change.content) if t == track else t for t in before.tracks
                ))
                new = replace(track, id=uid(), content=replace(
                    track.content, initial=replace(end, id=uid()), segments=(),
                ))
                create = replace(before, id=uid(), name="Invalid", tracks=(new,), skeletal_binding="New")
                for command in (
                    curve(shot.id, patch),
                    tracks(shot.id, v.TrackChangePatch(edit=patch)),
                    tracks(shot.id, change),
                    v.CommandPutMotion(value=put),
                    tracks(shot.id, v.TrackChangeCreate(track=new)),
                    v.CommandCreateMotion(value=create),
                ):
                    self.assert_rejected(session, code, command)
            self.assertEqual(read(session, shot.id), before)

    def test_imported_slot_shape_is_read_only_but_keys_are_editable(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            motion = import_spine(session, "animated-dark.json").motions["tint"]
            track = next(t for t in motion.track_data(motion.tracks)
                         if isinstance(t.content.segments[0].curve, v.MotionCurveStepped)
                         and t.content.initial.value != t.content.segments[0].end.value)
            key = track.content.initial
            segment, = track.content.segments
            linear = v.MotionCurveEditInterpolation(
                keys=(v.MotionKeyRef(track_id=track.id, key_id=key.id),),
                kind=v.MotionInterpolation.LINEAR,
            )
            changed = replacement(track, segments=(replace(segment, curve=v.MotionCurveLinear()),))
            for command in (curve(motion.id, linear), tracks(motion.id, changed)):
                self.assert_rejected(session, "READ_ONLY_MOTION_TRACK", command)
            # Move the original start key and insert a new one before it. The
            # stepped interval survives with both original IDs at a new index.
            new_start = replace(key, time=0.25, value=0.5)
            inserted = replace(segment, end=new_start, curve=v.MotionCurveLinear())
            change = replacement(track, initial=replace(key, id=uid()), segments=(inserted, segment))
            with session.draft("Edit keys") as draft:
                draft.apply(tracks(motion.id, change))
            self.assertEqual(session.model.motions["tint"].tracks.by_id(track.id).data().content,
                             change.content)

    def test_group_preserves_first_reflection_error_and_rolls_back(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            rotation, clip, key = uid(), uid(), uid()
            track = v.TrackData(
                id=uid(), extensions={}, binding=v.TrackBindingProperty(
                    key=v.PropertyKeyRotation(deformer=rotation, channel=v.RotationChannel.REFLECT_X),
                    contribution=v.Contribution.SELECTION,
                ), content=v.TrackContentNumeric(
                    before_first=v.BeforeFirst.EVALUATE, initial=v.MotionKey(id=key, time=0, value=0),
                    segments=(v.MotionSegment(end=v.MotionKey(id=uid(), time=1, value=1),
                                               curve=v.MotionCurveStepped(), frame_step=v.MotionFrameStepOff()),),
                ),
            )
            other = replace(track, id=uid(), binding=v.TrackBindingProperty(
                key=v.PropertyKeyModelOpacity(), contribution=v.Contribution.ABSOLUTE,
            ), content=replace(track.content, initial=replace(track.content.initial, id=uid()), segments=()))
            before = v.MotionClip(id=clip, name="Reflect", duration=1, fps=30, looping=False,
                                  restricted_beziers=False, events=(), track_order=(), tracks=(track, other),
                                  extensions={}, meta_extensions={})
            with session.draft("Reflection") as draft:
                draft.apply(v.CommandScene(edit=v.SceneEditCreate(
                    id=rotation, name="Rotation", object=v.SceneCreateRotation(),
                )), v.CommandCreateMotion(value=before))
            linear = v.MotionCurveEditInterpolation(
                keys=(v.MotionKeyRef(track_id=track.id, key_id=key),), kind=v.MotionInterpolation.LINEAR,
            )
            stepped = replace(linear, kind=v.MotionInterpolation.STEPPED)
            insert = v.MotionCurveEditInsertKey(track=other.id, id=uid(), time=0.75, value=0.25)
            for edits in ((linear,), (linear, stepped, insert), (insert, linear, stepped, insert)):
                self.assert_rejected(session, "INVALID_REFLECTION_KEYS", *(curve(clip, e) for e in edits))
            self.assert_rejected(session, "INVALID_REFLECTION_KEYS", tracks(
                clip, *(v.TrackChangePatch(edit=e) for e in (insert, linear, stepped)),
            ))
            self.assertEqual(read(session, clip), before)
