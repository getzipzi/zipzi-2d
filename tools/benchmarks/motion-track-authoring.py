"""Measure Python motion creation, existing-track edits and full-clip replay.

Run from the repository root with ./tools/dev-python tools/benchmarks/motion-track-authoring.py.
For Connected, add --host target/debug/examples/local_host_fixture.
All cases use the same scene. Readback, verification and undo are outside the timings.
"""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
from statistics import median
import subprocess
import tempfile
from time import perf_counter, sleep
from uuid import uuid4

import zipzi
from zipzi import values as v

COUNTS = (15, 60)
KINDS = ("parameters", "bones", "slots")
FPS = 30
KEYS = {3 * i: (i % 11) / 10 for i in range(41)}


def uid():
    return str(uuid4())


def setup(session):
    part = uid()
    rest = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
    commands = [
        v.CommandCreatePart(value=v.Part(
            id=part, name="Study", runtime_id=part, parent_id="", enabled=True, draw_order=0,
        ))
    ]
    for i in range(max(COUNTS)):
        bone, choice = uid(), uid()
        commands.extend([
            v.CommandCreateParameter(spec=v.ParameterCreateSpec(
                name=f"p{i}", runtime_id=f"p{i}", minimum=0, maximum=1, default_value=0,
            )),
            v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                id=bone, name=f"b{i}", length=1, inherit=v.Inherit.NORMAL, setup=rest,
            )),
            v.CommandRig(edit=v.RigEditCreateSlot(
                id=uid(), name=f"s{i}", bone=bone,
                placeholders=(v.Placeholder(id=choice, name="on"),), setup_placeholder_id=choice,
            )),
        ])
    with session.draft("Setup") as draft:
        draft.apply(*commands)


def read(session, motion_id):
    address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=motion_id)
    return session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)[0]


def replay(session, clip):
    # Input is already materialized. This control never edits an existing motion.
    start = perf_counter()
    with session.draft("Replay") as draft:
        draft.apply(v.CommandCreateMotion(value=clip))
    elapsed = perf_counter() - start
    actual = read(session, clip.id)
    assert actual == clip
    session.undo()
    return elapsed


def create(session, kind, count):
    model = session.model
    items = getattr(model, kind)
    start = perf_counter()
    edit = model.edit()
    motion = edit.motion("Example", fps=FPS, end_frame=max(KEYS))
    for i in range(count):
        if kind == "parameters":
            motion.parameter(items[f"p{i}"], KEYS)
        elif kind == "bones":
            motion.bone(items[f"b{i}"], v.BoneChannel.ROTATION, KEYS)
        elif kind == "slots":
            motion.slot_color(items[f"s{i}"], v.SlotColorChannel.ALPHA, KEYS)
    built = perf_counter()
    with session.draft("Create") as draft:
        outcomes = edit.apply(draft)
    published = perf_counter()
    clip = read(session, motion.id)
    tracks = clip.tracks if kind == "parameters" else clip.skeletal.channels.scalars
    assert len(tracks) == count
    for track in tracks:
        curve = track if kind == "parameters" else track.curve
        keys = [curve.initial, *(segment.end for segment in curve.segments)]
        for key, (frame, value) in zip(keys, KEYS.items(), strict=True):
            assert abs(key.value - value) < 1e-6 and abs(key.time - frame / FPS) < 1e-6
    session.undo()
    return clip, (len(outcomes), built - start, published - built, replay(session, clip))


def handles(clip_id, track):
    """One interpolation command and two handle writes per interval."""
    def command(edit):
        return v.CommandMotionCurve(clip=clip_id, edit=edit)

    def ref(key):
        return v.MotionKeyRef(track_id=track.id, key_id=key)

    ids = [track.initial_key_id, *(segment.key_id for segment in track.curve.segments)]
    yield command(v.MotionCurveEditInterpolation(
        keys=tuple(map(ref, ids[:-1])), kind=v.MotionInterpolation.BEZIER,
    ))
    left = track.curve.initial
    for segment in track.curve.segments:
        right = segment.end
        third = (right.time - left.time) / 3
        for handle, time, value in (
            (v.MotionBezierHandle.CONTROL1, left.time + third, left.value),
            (v.MotionBezierHandle.CONTROL2, right.time - third, right.value),
        ):
            yield command(v.MotionCurveEditBezierHandle(
                end=ref(segment.key_id), handle=handle, point=v.MotionPoint(time=time, value=value),
            ))
        left = right


def reshape(session, clip):
    with session.draft("Restore keys") as draft:
        draft.apply(v.CommandCreateMotion(value=clip))
    start = perf_counter()
    batches = [tuple(handles(clip.id, track)) for track in clip.skeletal.channels.scalars]
    built = perf_counter()
    with session.draft("Reshape existing tracks") as draft:
        count = sum(len(draft.apply(*batch)) for batch in batches)
    published = perf_counter()
    shaped = read(session, clip.id)
    expected = {cmd.edit.end.key_id: [] for batch in batches for cmd in batch[1:]}
    for batch in batches:
        for cmd in batch[1:]:
            expected[cmd.edit.end.key_id].append(cmd.edit.point)
    for track in shaped.skeletal.channels.scalars:
        for segment in track.curve.segments:
            for point, target in zip(segment.spine_bezier, expected.pop(segment.key_id), strict=True):
                assert abs(point.time - target.time) < 1e-6 and abs(point.value - target.value) < 1e-6
    assert not expected
    session.undo()
    restored = read(session, clip.id)
    assert restored == clip
    session.undo()
    return count, built - start, published - built, replay(session, shaped)


def sample(session, count, trials):
    results = {kind: [] for kind in (*KINDS, "bone_handles")}
    for kind in KINDS:
        for _ in range(trials):
            clip, metrics = create(session, kind, count)
            results[kind].append(metrics)
            if kind == "bones":
                results["bone_handles"].append(reshape(session, clip))
    return results


@contextmanager
def connected(host):
    """Run an isolated fixture and never attach to a live Editor."""
    with tempfile.TemporaryDirectory(dir=None if os.name == "nt" else "/tmp") as folder:
        profile = "bench"
        env = dict(os.environ, ZIPZI_RUNTIME_DIR=folder, ZIPZI_RUNTIME_PROFILE=profile)
        for name in ("ZIPZI_DEV_SESSION_DIR", "ZIPZI_DEV_PID_FILE", "ZIPZI_DEV_READY_FILE",
                     "ZIPZI_RUNTIME_OWNER_FD"):
            env.pop(name, None)
        if os.name == "nt":
            from zipzi._windows_pipe import endpoint_name
            endpoint = endpoint_name(Path(folder), profile)
        else:
            endpoint = Path(folder) / f"{profile}.sock"
        with subprocess.Popen([host.resolve()], env=env, stdout=subprocess.DEVNULL) as process:
            try:
                deadline = perf_counter() + 30
                while True:
                    if process.poll() is not None:
                        raise RuntimeError(f"Fixture exited with status {process.returncode}")
                    try:
                        runtime = zipzi.connect(endpoint=endpoint, timeout=180)
                        break
                    except (FileNotFoundError, ConnectionRefusedError):
                        if perf_counter() >= deadline:
                            raise TimeoutError("Fixture startup")
                        sleep(0.01)
                with runtime:
                    yield runtime
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, help="Path to the local_host_fixture executable")
    args = parser.parse_args()
    with (connected(args.host) if args.host else zipzi.local()) as runtime:
        session = runtime.sessions.create()
        setup(session)
        sample(session, 1, 1)
        print("tracks,case,commands,build_ms,apply_publish_ms,replay_create_ms")
        for count in COUNTS:
            for kind, rows in sample(session, count, 3).items():
                commands, *seconds = map(median, zip(*rows, strict=True))
                times = ",".join(f"{s * 1000:.2f}" for s in seconds)
                print(f"{count},{kind},{commands},{times}", flush=True)


if __name__ == "__main__":
    main()
