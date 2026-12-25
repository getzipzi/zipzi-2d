"""Measure Python motion creation, existing-track edits and full-clip replay.

Run from the repository root with ./tools/dev-python tools/benchmarks/motion-track-authoring.py.
For Connected, add --host target/debug/examples/local_host_fixture.
Use --mixed for an additional clip with all three targets. Timings are
medians of three trials by default. Apply includes entering the draft, and publish measures
the draft exit, including commit. Bounds are for the combined time.
All cases use the same scene. Readback, verification and undo are outside the timings.
"""

import argparse
from contextlib import contextmanager
from dataclasses import replace
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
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


def command_bytes(commands):
    """Compact JSON command arrays, excluding request envelope and responses."""
    return len(json.dumps([c.to_wire() for c in commands], separators=(",", ":")).encode())


def create(session, kind, count):
    model = session.model
    collections = {name: getattr(model, name) for name in (KINDS if kind == "mixed" else (kind,))}
    start = perf_counter()
    edit = model.edit()
    motion = edit.motion("Example", fps=FPS, end_frame=max(KEYS))
    for i in range(count):
        target = KINDS[i % len(KINDS)] if kind == "mixed" else kind
        items = collections[target]
        if target == "parameters":
            motion.parameter(items[f"p{i}"], KEYS)
        elif target == "bones":
            motion.bone(items[f"b{i}"], v.BoneChannel.ROTATION, KEYS)
        elif target == "slots":
            motion.slot_color(items[f"s{i}"], v.SlotColorChannel.ALPHA, KEYS)
    built = perf_counter()
    with session.draft("Create") as draft:
        outcomes = edit.apply(draft)
        applied = perf_counter()
    published = perf_counter()
    clip = read(session, motion.id)
    tracks = clip.tracks
    assert len(outcomes) == 1
    assert len(tracks) == count
    for track in tracks:
        curve = track.content
        keys = [curve.initial, *(segment.end for segment in curve.segments)]
        for key, (frame, value) in zip(keys, KEYS.items(), strict=True):
            assert abs(key.value - value) < 1e-6 and abs(key.time - frame / FPS) < 1e-6
    session.undo()
    return clip, (len(outcomes), 1, command_bytes(motion._commands()), built - start, published - built, replay(session, clip),
                  applied - built, published - applied)


def handles(clip_id, track):
    """One interpolation command and two handle writes per interval."""
    def command(edit):
        return v.CommandMotionCurve(clip=clip_id, edit=edit)

    def ref(key):
        return v.MotionKeyRef(track_id=track.id, key_id=key)

    ids = [track.content.initial.id, *(segment.end.id for segment in track.content.segments)]
    yield command(v.MotionCurveEditInterpolation(
        keys=tuple(map(ref, ids[:-1])), kind=v.MotionInterpolation.BEZIER,
    ))
    left = track.content.initial
    for segment in track.content.segments:
        right = segment.end
        third = (right.time - left.time) / 3
        for handle, time, value in (
            (v.MotionBezierHandle.CONTROL1, left.time + third, left.value),
            (v.MotionBezierHandle.CONTROL2, right.time - third, right.value),
        ):
            yield command(v.MotionCurveEditBezierHandle(
                end=ref(segment.end.id), handle=handle, point=v.MotionPoint(time=time, value=value),
            ))
        left = right


def reshape(session, clip):
    with session.draft("Restore keys") as draft:
        draft.apply(v.CommandCreateMotion(value=clip))
    start = perf_counter()
    batches = [tuple(handles(clip.id, track)) for track in clip.tracks]
    built = perf_counter()
    with session.draft("Reshape existing tracks") as draft:
        count = sum(len(draft.apply(*batch)) for batch in batches)
        applied = perf_counter()
    published = perf_counter()
    shaped = read(session, clip.id)
    expected = {cmd.edit.end.key_id: [] for batch in batches for cmd in batch[1:]}
    for batch in batches:
        for cmd in batch[1:]:
            expected[cmd.edit.end.key_id].append(cmd.edit.point)
    for track in shaped.tracks:
        for segment in track.content.segments:
            for point, target in zip((segment.curve.control1, segment.curve.control2), expected.pop(segment.end.id), strict=True):
                assert abs(point.time - target.time) < 1e-6 and abs(point.value - target.value) < 1e-6
    assert not expected
    session.undo()
    restored = read(session, clip.id)
    assert restored == clip
    session.undo()
    return shaped, (count, len(batches), sum(map(command_bytes, batches)),
                    built - start, published - built, replay(session, shaped),
                    applied - built, published - applied)


def fit(track):
    content = track.content
    left = content.initial
    intervals = []
    for segment in content.segments:
        right = segment.end
        third = (right.time - left.time) / 3
        curve = v.MotionCurveBezier(
            control1=v.MotionPoint(time=left.time + third, value=left.value),
            control2=v.MotionPoint(time=right.time - third, value=right.value),
        )
        intervals.append(replace(segment, curve=curve))
        left = right
    return v.TrackChangeReplaceContent(
        track=track.id, content=replace(content, segments=tuple(intervals)),
    )


def replace_existing(session, clip, expected, *, high_level=False):
    with session.draft("Restore keys") as draft:
        draft.apply(v.CommandCreateMotion(value=clip))
    if high_level:
        model = session.model
        motion = model.motions.by_id(clip.id)
        tracks = tuple(motion.tracks)
    start = perf_counter()
    command = v.CommandMotionTracks(
        clip=clip.id, sharing=v.TrackSharing.REJECT,
        changes=tuple(map(fit, clip.tracks)),
    )
    if high_level:
        edit = model.edit()
        edit.replace_tracks(motion, {
            track: change.content
            for track, change in zip(tracks, command.changes, strict=True)
        })
    built = perf_counter()
    with session.draft("Replace intervals") as draft:
        outcomes = edit.apply(draft) if high_level else draft.apply(command)
        applied = perf_counter()
    published = perf_counter()
    assert len(outcomes) == 1
    assert read(session, clip.id) == expected
    session.undo()
    assert read(session, clip.id) == clip
    session.undo()
    return (len(outcomes), 1, command_bytes([command]), built - start,
            published - built, replay(session, expected), applied - built, published - applied)


def sample(session, count, trials, mixed=False):
    results = {kind: [] for kind in (*KINDS, "bone_handles", "replace_content", "edit_replace_tracks")}
    for kind in KINDS:
        for _ in range(trials):
            clip, metrics = create(session, kind, count)
            results[kind].append(metrics)
            if kind == "bones":
                shaped, metrics = reshape(session, clip)
                results["bone_handles"].append(metrics)
                results["replace_content"].append(replace_existing(session, clip, shaped))
                results["edit_replace_tracks"].append(
                    replace_existing(session, clip, shaped, high_level=True)
                )
    if mixed:
        results["mixed"] = [create(session, "mixed", count)[1] for _ in range(trials)]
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
    parser.add_argument("--mixed", action="store_true", help="Also create parameter, bone and Slot tracks in one motion")
    parser.add_argument("--trials", type=int, default=3,
                        help="Use 1 when alternating checkouts in separate warmed processes")
    args = parser.parse_args()
    if args.trials < 1:
        parser.error("--trials must be positive")
    with (connected(args.host) if args.host else zipzi.local()) as runtime:
        session = runtime.sessions.create()
        setup(session)
        sample(session, 1, 1)
        print("tracks,case,commands,batches,command_bytes,build_ms,apply_publish_ms,replay_create_ms,apply_ms,publish_ms,total_min_ms,total_max_ms")
        for count in COUNTS:
            for kind, rows in sample(session, count, args.trials, args.mixed).items():
                commands, batches, size, *seconds = map(median, zip(*rows, strict=True))
                times = ",".join(f"{s * 1000:.2f}" for s in seconds)
                publish = [row[4] * 1000 for row in rows]
                bounds = f"{min(publish):.2f},{max(publish):.2f}"
                print(f"{count},{kind},{commands},{batches},{size},{times},{bounds}", flush=True)
    if sys.platform in ("darwin", "linux"):
        import resource
        scale = 1 if sys.platform == "darwin" else 1024
        for label, who in [("client", resource.RUSAGE_SELF), ("children", resource.RUSAGE_CHILDREN)]:
            peak = resource.getrusage(who).ru_maxrss * scale / 2**20
            print(f"{label} peak RSS {peak:.1f} MiB", file=sys.stderr)


if __name__ == "__main__":
    main()
