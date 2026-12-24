"""Exercise FK key editing on the same document as the sword and hair binding case."""
from dataclasses import replace
import json
import math
from uuid import uuid4

import zipzi
from zipzi import values as v
from zipzi.docs.recipes import read_all


def check_arm_pose(test, session, example, arm, wrist, bend, blade):
    clip_id = str(uuid4())
    track = v.TrackData(
        id=str(uuid4()), extensions={},
        binding=v.TrackBindingProperty(key=v.PropertyKeyParameter(parameter=bend), contribution=v.Contribution.ABSOLUTE),
        content=v.TrackContentNumeric(before_first=v.BeforeFirst.EVALUATE,
            initial=v.MotionKey(id=str(uuid4()), time=0, value=0.5), segments=()))
    clip = v.MotionClip(id=clip_id, name='Lift sword', duration=1, fps=30, looping=False,
                        restricted_beziers=False, tracks=(track,), track_order=(), events=(),
                        extensions={}, meta_extensions={})
    with session.draft('Create parameter-driven motion') as draft:
        draft.apply(v.CommandCreateMotion(value=clip))

    def sample(frame=12):
        pose = v.SampleInputClip(clip=clip_id, unit=v.MotionTimeUnit.FRAMES, times=(frame,))
        with session.samples(v.SampleRequest(input=pose, bones=v.BoneSelection())) as job:
            job.wait()
            with job.blob() as blob:
                return json.loads(read_all(blob))['frames'][0]

    def worlds(frame):
        return {r['bone_id']: r['world'] for r in frame['bones']}

    def near(actual, expected):
        for a, b in zip(actual, expected, strict=True):
            test.assertAlmostEqual(a, b, places=4)

    def direction(world):
        return math.degrees(math.atan2(*reversed(world['x_axis'])))

    def write(*targets, frame=12):
        with session.draft('Key FK') as draft:
            draft.apply(v.CommandWriteBonePose(clip=clip_id, frame=frame, targets=targets))

    def tracks():
        result = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip_id),)))
        saved, = result.records(v.MotionClip)
        test.assertEqual(saved.tracks[0], track)
        return {(t.binding.key.bone, t.binding.key.channel): t for t in saved.tracks[1:]}

    initial = sample()
    scope = dict(session=session, forearm=arm.id, wrist=wrist, clip_id=clip_id)
    exec(example, scope)
    posed = sample()
    joints = worlds(posed)
    near(joints[wrist]['origin'], (12, 7))
    near([direction(joints[wrist])], [40])
    near([(direction(joints[arm.id]) - direction(worlds(initial)[arm.id])) % 360], [25])
    sword = next(d for d in posed['geometry']['drawables'] if d['id'] == blade)
    near([sword['positions'][0][k] for k in ('x', 'y')], (12, 7))
    session.undo()
    test.assertEqual(worlds(sample()), worlds(initial))
    write(scope['turn'])
    local_reference = worlds(sample())[wrist]
    session.undo()
    write(scope['turn'], scope['place'])
    test.assertEqual(worlds(sample()), joints)
    original = tracks()
    write(replace(scope['place'], x=None, y=None, rotation=-30))
    updated = tracks()
    test.assertEqual(original.keys(), updated.keys())
    for key, old in original.items():
        if key == (wrist, v.BoneChannel.ROTATION):
            test.assertEqual((old.id, old.content.initial.id), (updated[key].id, updated[key].content.initial.id))
        else:
            test.assertEqual(updated[key], old)
    near([direction(worlds(sample())[wrist])], [-30])

    for space, axes in ((v.BonePoseSpace.PARENT, arm.id), (v.BonePoseSpace.LOCAL, wrist)):
        before = worlds(sample())
        target = v.BonePoseTarget(bone=wrist, mode=v.BonePoseMode.OFFSET, space=space, x=2)
        write(target, frame=12.5)
        expected = [o + 2 * a for o, a in zip(before[wrist]['origin'], before[axes]['x_axis'])]
        near(worlds(sample(12.5))[wrist]['origin'], expected)
        session.undo()
    # Reapplying an absolute Local target at the same frame is idempotent.
    local_set = v.BonePoseTarget(bone=wrist, space=v.BonePoseSpace.LOCAL, mode=v.BonePoseMode.SET,
                                 x=1, y=-2, rotation=45)
    write(local_set)
    local_pose = worlds(sample())[wrist]
    x_axis, y_axis = local_reference['x_axis'], local_reference['y_axis']
    near(local_pose['origin'], [o + x - 2 * y for o, x, y in zip(local_reference['origin'], x_axis, y_axis)])
    diagonal = [x + y for x, y in zip(x_axis, y_axis)]
    near([direction(local_pose)], [math.degrees(math.atan2(diagonal[1], diagonal[0]))])
    write(local_set)
    near(worlds(sample())[wrist]['origin'], local_pose['origin'])
    near(worlds(sample())[wrist]['x_axis'], local_pose['x_axis'])

    source = session.source
    for bad, code in ((replace(scope['place'], bone=str(uuid4())), 'MISSING_BONE'),
                      (scope['turn'], 'DUPLICATE_BONE')):
        with test.assertRaises(zipzi.SdkFailure) as failure:
            write(scope['turn'], bad)
        test.assertEqual(failure.exception.code, code)
        test.assertEqual(session.source, source)
    with test.assertRaises(zipzi.SdkFailure) as failure, session.draft('Collapse forearm') as draft:
        draft.apply(v.CommandPutBone(bone=replace(arm, setup=replace(arm.setup, scale_x=0))),
                    v.CommandWriteBonePose(clip=clip_id, frame=12, targets=(scope['place'],)))
    test.assertEqual(failure.exception.code, 'SINGULAR_BONE_SPACE')
    test.assertEqual(session.source, source)
    with test.assertRaises(zipzi.SdkFailure) as failure:
        write(local_set, frame=30.5)
    test.assertEqual(failure.exception.code, 'INVALID_MOTION_KEY_TIME')

    short = replace(clip, id=str(uuid4()), name='Fractional endpoint', duration=0.49, tracks=())
    with session.draft() as draft:
        draft.apply(v.CommandCreateMotion(value=short))
    summary, = session.query(v.QueryMotionSummaries(clip=short.id, offset=0, limit=1)).records(v.MotionSummary)
    last = summary.duration * summary.fps
    target = replace(local_set, x=None, y=None)
    command = v.CommandWriteBonePose(clip=short.id, frame=last, targets=(target,))
    with session.draft() as draft:
        draft.apply(command)
    track, = session.query(v.QueryMotionTracks(clip=short.id, offset=0, limit=1)).records(v.MotionTrackSummary)
    keys = session.query(v.QueryMotionKeys(clip=short.id, track=track.id, offset=0, limit=4)).records(v.MotionKey)
    test.assertEqual(keys[-1].time, summary.duration)
    with test.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
        draft.apply(replace(command, frame=last + 1))
    test.assertEqual(failure.exception.code, 'INVALID_MOTION_KEY_TIME')
    return sample
