"""V5 Local/Connected parity and recovery against a real Runtime process."""
from contextlib import contextmanager
from dataclasses import FrozenInstanceError, replace
import math
import os
from pathlib import Path
import subprocess
import tempfile
import sys
import time
import unittest
from unittest.mock import patch
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[3]
if source_client := os.environ.get('ZIPZI_KERNEL_SOURCE_CLIENT'):
    sys.path.insert(0, source_client)
if native := os.environ.get('ZIPZI_KERNEL_NATIVE'):
    sys.path.insert(0, native)

sys.path.append(str(Path(__file__).resolve().parent))
from observation_cases import ObservationCases
from animation_cases import AnimationCases
from motion_track_cases import MotionTrackCases

import zipzi
from zipzi import values as v

FIXTURE = ROOT / 'target/debug/examples' / ('local_host_fixture.exe' if os.name == 'nt' else 'local_host_fixture')


@contextmanager
def connected(drop='', **settings):
    with tempfile.TemporaryDirectory(prefix='zipzi-v5-', dir=None if os.name == 'nt' else '/tmp') as directory:
        profile = 'test'
        env = dict(os.environ, ZIPZI_RUNTIME_DIR=directory, ZIPZI_RUNTIME_PROFILE=profile,
                   ZIPZI_TEST_DROP_RESPONSE=drop, **settings)
        for key in ('ZIPZI_DEV_SESSION_DIR', 'ZIPZI_DEV_PID_FILE', 'ZIPZI_DEV_READY_FILE', 'ZIPZI_RUNTIME_OWNER_FD'):
            env.pop(key, None)
        if editor := os.environ.get('ZIPZI_KERNEL_EDITOR_HOST'):
            command = [editor, '--no-window']
        else:
            command = [os.environ.get('ZIPZI_KERNEL_HOST', str(FIXTURE))]
        if os.name == 'nt':
            from zipzi._windows_pipe import endpoint_name
            endpoint = endpoint_name(Path(directory), profile)
        else:
            endpoint = Path(directory) / f'{profile}.sock'
        process = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            deadline = time.monotonic() + 30
            while True:
                if process.poll() is not None:
                    raise AssertionError(process.stderr.read().decode())
                try:
                    runtime = zipzi.connect(endpoint=endpoint, timeout=2)
                    break
                except (FileNotFoundError, ConnectionRefusedError):
                    if time.monotonic() >= deadline:
                        raise TimeoutError('Host startup')
                    time.sleep(.01)
            with runtime:
                yield runtime
        finally:
            if process.poll() is None:
                process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            process.stderr.close()


def create(id=None, name='p'):
    return v.CommandCreateParameter(spec=v.ParameterCreateSpec(id=id, name=name, minimum=-1, maximum=1, default_value=0))


def query(id):
    return v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.PARAMETER,id=id),))


def installed_example(page, name):
    from importlib.resources import files
    import re
    source = files('zipzi').joinpath('docs', page).read_text(encoding='utf-8')
    match = re.search(r'<!-- example: ' + re.escape(name) + r' -->\n```python\n(.*?)\n```', source, re.DOTALL)
    if match is None:
        raise AssertionError('Missing installed example: ' + name)
    return compile(match[1], page + '#' + name, 'exec')


def documented_example(name, arguments):
    from contextlib import redirect_stdout
    import io
    from unittest.mock import patch
    output = io.StringIO()
    with patch.object(sys, 'argv', [name + '.py', *arguments]), redirect_stdout(output):
        exec(installed_example('getting-started.md', name), {'__name__': '__main__'})
    return output.getvalue()


class Values(unittest.TestCase):
    def test_bone_defaults_to_a_pivot(self):
        setup = v.BoneLocal(x=25, y=50, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
        bone = v.Bone(id=str(uuid4()), name="Pivot", inherit=v.Inherit.NORMAL, setup=setup)
        self.assertEqual(bone.length, 0.)
        self.assertEqual(replace(bone, length=24.).length, 24.)

    def test_observation_straight_rgba(self):
        from io import BytesIO
        from PIL import Image
        from zipzi.inspection import straight_rgba
        pixels = bytes([100, 50, 25, 128, 0, 0, 0, 0, 20, 30, 90, 255])
        out = BytesIO()
        Image.frombytes('RGBA', (3, 1), pixels).save(out, format='PNG')
        png = out.getvalue()
        decoded = straight_rgba((dict(alpha_mode='premultiplied'), png))
        self.assertEqual(decoded.tobytes(), bytes([199, 100, 50, 128, 0, 0, 0, 0, 20, 30, 90, 255]))
        self.assertEqual(straight_rgba((dict(alpha_mode='straight'), png)).tobytes(), pixels)
        for header in ({'alpha_mode': 'invalid'}, {}, {'width': 5, 'alpha_mode': 'straight'}):
            with self.assertRaises(ValueError):
                straight_rgba((header, png))

    def test_clip_selection_wire_distinguishes_full_and_empty(self):
        clip = v.SampleInputClip(clip='motion', unit=v.MotionTimeUnit.FRAMES, times=(0,))
        self.assertNotIn('selection', clip.to_wire())
        empty = v.ClipSelection(mode=v.ClipSelectionMode.ONLY, items=())
        filtered = replace(clip, selection=empty)
        self.assertEqual(filtered.to_wire()['selection'], {'mode': 'only', 'items': []})
        self.assertEqual(v.SampleInput.from_wire(filtered.to_wire()), filtered)

    def test_adaptive_generation_requires_host_capability(self):
        from unittest.mock import Mock
        from zipzi._kernel import Runtime

        backend = Mock(connection_info={"capabilities": ["editor_mesh_generate"]})
        runtime = Runtime(backend)
        with self.assertRaises(zipzi.SdkFailure) as error:
            runtime.generate_mesh(1, 1, alpha=b'x')
        self.assertEqual(error.exception.code, "UNSUPPORTED_OPERATION")
        backend.request.assert_not_called()

    def test_physics_extensions_preserve_unknown_fields_and_typed_edits(self):
        entry = v.PhysicsDictionaryEntry.from_wire({"Id": "original", "Name": "Hair", "vendor": [3]})
        self.assertEqual(dict(entry.extensions), {"vendor": (3,)})
        self.assertEqual(replace(entry, Id="edited").to_wire(),
                         {"Id": "edited", "Name": "Hair", "vendor": [3]})
        with self.assertRaisesRegex(ValueError, "declared field Id"):
            replace(entry, extensions={"Id": "stale"}).to_wire()

    def test_installed_reference_is_complete_and_readable_offline(self):
        from importlib.resources import as_file, files
        from types import ModuleType
        import re
        from urllib.parse import unquote, urlsplit

        package = files('zipzi')
        reference = package.joinpath('docs/reference')
        index = reference.joinpath('index.md').read_text(encoding='utf-8')
        for exported in zipzi.__all__:
            self.assertIn('zipzi.' + exported, index)
        for domain in v.__all__:
            module = getattr(v, domain)
            if not isinstance(module, ModuleType):
                continue
            page = reference.joinpath('values-' + domain + '.md').read_text(encoding='utf-8')
            if domain in ('motion', 'sampling'):
                self.assertIn('](../animation.md)', page)
            for exported in module.__all__:
                owner = getattr(module, exported).__module__.rsplit('.', 1)[-1]
                if owner == domain:
                    self.assertIn('## zipzi.values.' + exported + '\n', page)
                else:
                    anchor = 'zipzi-values-' + exported.lower()
                    self.assertIn(f'<a id="{anchor}"></a>[{exported}](values-{owner}.md#{anchor})', page)
        with as_file(package) as root:
            anchors = {}
            local_links = []
            for page in root.rglob('*.md'):
                prose = page.read_text(encoding='utf-8')
                prose = re.sub(r'^```[^\n]*\n.*?^```[ \t]*$', '', prose, flags=re.MULTILINE | re.DOTALL)
                headings = set()
                for heading in re.findall(r'^#{1,6} +(.+)$', prose, re.MULTILINE):
                    base = re.sub(r'[^\w -]', '', heading.lower()).strip().replace(' ', '-')
                    slug = base
                    suffix = 0
                    while slug in headings:
                        suffix += 1
                        slug = f'{base}-{suffix}'
                    headings.add(slug)
                anchors[page.resolve()] = headings | set(re.findall(r'<a id="([^"]+)">', prose))
                local_links.extend((page, href) for href in re.findall(r'\]\(([^)]+)\)', prose))
            for page, href in local_links:
                link = urlsplit(href)
                if link.scheme or link.netloc:
                    continue
                target = (page.parent / unquote(link.path) if link.path else page).resolve()
                message = f'{page.relative_to(root)} links to {href}'
                self.assertTrue(target.is_file(), message)
                if link.fragment:
                    self.assertIn(unquote(link.fragment), anchors.get(target, ()), message)

    def test_domain_imports_share_types_and_resolve_runtime_annotations(self):
        from importlib import import_module
        from types import ModuleType
        from typing import get_type_hints
        import pickle
        from zipzi.values.meshes import Mesh, MeshGeometry
        from zipzi.values.parameters import Parameter

        self.assertIs(v.Mesh, Mesh)
        self.assertIs(v.Parameter, Parameter)
        self.assertIs(v.MeshGeometry, MeshGeometry)
        self.assertIs(v.scene.Bone, v.rig.Bone)
        self.assertIs(v.Bone, v.rig.Bone)
        self.assertIs(v.scene.RigEditSetSkinMapping, v.rig.RigEditSetSkinMapping)
        self.assertIs(v.scene.WeightedVertex, v.meshes.WeightedVertex)
        self.assertIs(v.common.ConstraintKindIk, v.rig.ConstraintKindIk)
        self.assertIs(v.physics.PhysicsConfig, v.rig.PhysicsConfig)
        self.assertIs(pickle.loads(b'czipzi.values.scene\nBone\n.'), v.rig.Bone)
        self.assertIn('Bind position', zipzi.describe('values.meshes.BoneInfluence').documentation)
        self.assertIs(get_type_hints(v.CommandCreateMesh)['spec'], v.MeshCreateSpec)
        self.assertEqual(get_type_hints(v.MeshGeometry)['positions'], tuple[v.Vec2, ...])
        for name in v.__all__:
            member = getattr(v, name)
            if isinstance(member, ModuleType):
                self.assertIs(member, import_module('zipzi.values.' + name))
                continue
            self.assertTrue(member.__module__.startswith('zipzi.values.'))
            with self.subTest(type=name):
                get_type_hints(member)
        self.assertIn('zipzi.values.meshes.Mesh', zipzi.describe('values.meshes').children)
        self.assertIn('vertex_ids', zipzi.describe('values.meshes.Mesh').format())
        point = v.Vec2(x=1, y=2)
        self.assertEqual(pickle.loads(pickle.dumps(point)), point)

    def test_offline_help_follows_public_paths_and_pages_without_a_host(self):
        from importlib.resources import files
        from unittest.mock import patch
        with patch.object(zipzi, 'local', side_effect=AssertionError('No host for help')), \
             patch.object(zipzi, 'connect', side_effect=AssertionError('No host for help')):
            self.assertIn('zipzi.Session', zipzi.describe().children)
            self.assertIn('zipzi.Runtime.sessions', zipzi.describe('Runtime').children)
            self.assertIn('zipzi.Runtime.sessions.attach', zipzi.describe('Runtime.sessions').children)
            self.assertIn('zipzi.Blob.length', zipzi.describe('Blob').children)
            self.assertIn('Type: int', zipzi.describe('Blob.length').documentation)
            self.assertIn('Type: str', zipzi.describe('Session.id').documentation)
            self.assertIn('Type: WireMap', zipzi.describe('Blob.info').documentation)
            self.assertIn('document', zipzi.describe('Runtime.sessions.create').documentation)
            method = zipzi.describe('Session.query')
            self.assertIn('source', method.signature)
            self.assertIn('records', method.documentation)
            command = zipzi.describe('values.CommandCreateParameter')
            self.assertIn('spec', command.signature)
            self.assertIn('zipzi.values.CommandCreateParameter',
                          zipzi.describe('values.Command', limit=64).children)
            self.assertIn('from_wire', zipzi.describe('values.Parameter.from_wire').path)
            self.assertIn('durable', zipzi.describe('results.SaveReceipt').format())
            self.assertEqual(zipzi.describe('results.SaveReceipt').children, ())
            self.assertIn('slot', zipzi.describe('results.MeshPlacement').format())
            self.assertIn('issues', zipzi.describe('results.AnimationDiagnostics').format())
            self.assertIn('zipzi.inspection.observe_framed', zipzi.describe('inspection').children)
            self.assertIn('follow', zipzi.describe('inspection.observe_framed').signature)
            self.assertIn('end key', zipzi.describe('values.MotionCurveEditBezierHandle').documentation)
            self.assertIn('zipzi.values.ObjectKind.MESH', zipzi.describe('values.ObjectKind', limit=64).children)
            self.assertIn("'mesh'", zipzi.describe('values.ObjectKind.MESH').format())
            paths, offset = [], 0
            while True:
                page = zipzi.describe('values', offset=offset, limit=7)
                self.assertLessEqual(len(page.children), 7)
                paths.extend(page.children)
                if page.next_offset is None: break
                offset = page.next_offset
            self.assertEqual(len(paths), len(set(paths)))
            self.assertEqual(set(paths), {'zipzi.values.' + name for name in v.__all__})
            self.assertTrue(files('zipzi').joinpath('docs/guide.md').is_file())
            for path in ('Session.missing', '_kernel', 'values.__dict__', 'values.'):
                with self.assertRaises(KeyError): zipzi.describe(path)
            for options in ({'limit': 0}, {'offset': -1}, {'limit': 65}):
                with self.assertRaises(ValueError): zipzi.describe(**options)

    def test_large_value_previews_preserve_complete_wire_content(self):
        value = v.ImageInputRgba(width=100, height=100, bytes=tuple(range(256)) * 100)
        self.assertLess(len(repr(value)), 300)
        self.assertEqual(len(value.to_wire()['bytes']), 25600)
        self.assertEqual(v.ImageInput.from_wire(value.to_wire()), value)
        identity = str(uuid4())
        reference = v.SceneReferenceResolved(object_id=identity)
        self.assertIn(identity, repr(reference))
        command = v.CommandRename(target=v.ObjectAddress(kind=v.ObjectKind.PARAMETER, id=identity), name='Angle')
        self.assertIn(identity, repr(command))

    def test_optional_observation_fields_roundtrip(self):
        pose = v.SampleInputParameters(values=({},))
        request = v.SampleRequest(input=pose)
        view = v.ObservationView(width=16, height=16, roi=(0, 0, 1, 1))
        for value, fields in [(request, ("function_target", "skin_weights", "bones")),
                              (view, ("diagnostics", "skin_weights", "bones"))]:
            for field in fields:
                self.assertIsNone(value.to_wire()[field])
        self.assertEqual(v.SampleRequest.from_wire(request.to_wire()), request)
        self.assertEqual(v.ObservationView.from_wire(view.to_wire()), view)
        self.assertIn("bones", replace(request, bones=v.BoneSelection()).to_wire())
        self.assertEqual(replace(request, function_target="strand").to_wire()["function_target"], "strand")
        self.assertIn("diagnostics", replace(view, diagnostics=v.ObservationDiagnostics()).to_wire())

    def test_timed_track_roundtrip(self):
        track = v.TrackData(
            id=str(uuid4()), binding=v.TrackBindingPhysicsReset(constraint="spring"),
            content=v.TrackContentPhysicsReset(keys=(v.PhysicsResetKey(time=0.25),)),
            extensions={},
        )
        self.assertEqual(track.content.keys[0].id, "")
        self.assertEqual(v.TrackData.from_wire(track.to_wire()), track)
        empty = replace(track, binding=v.TrackBindingDrawOrder(), content=v.TrackContentDrawOrder(keys=()))
        self.assertEqual(v.TrackData.from_wire(empty.to_wire()), empty)

    def test_snapshot_records_decode_values_and_reject_non_object_queries(self):
        source = v.QuerySourcePublished(value=v.Version(session=str(uuid4()), generation=0, revision=0))
        snapshot = zipzi.Snapshot(source, 'content', {'records': (
            {'address': {'kind': 'parameter', 'id': 'p'},
             'value': v.ParameterCreateSpec(name='Angle', minimum=0, maximum=1, default_value=0).to_wire()},
        )})
        self.assertEqual(snapshot.records(v.ParameterCreateSpec)[0].name, 'Angle')
        with self.assertRaises(TypeError): zipzi.Snapshot(source, 'content', {}).records(v.Parameter)
        with self.assertRaises(TypeError): snapshot.records(v.Mesh)

    def test_nested_values_are_owned_immutable_and_roundtrip(self):
        commands=[create()]
        source=v.DraftSource(draft=str(uuid4()),base=v.Version(session=str(uuid4()),generation=0,revision=0),sequence=0)
        operation=v.OperationBatch(expected=source,commands=commands)
        commands.clear()
        self.assertEqual(len(operation.commands),1)
        self.assertEqual(v.Operation.from_wire(operation.to_wire()),operation)
        with self.assertRaises(FrozenInstanceError): operation.commands=()
        with self.assertRaises(ValueError): v.Vec2(x=float('nan'),y=0)
        with self.assertRaises(ValueError): v.Vec2(x=1e40,y=0)
        with self.assertRaises(TypeError): v.Version(session=str(uuid4()),generation=True,revision=0)


class Lifecycle(AnimationCases, MotionTrackCases, ObservationCases):
    def test_channel_setup_and_blob_reads(self):
        channel = v.ConstraintChannel.BEND_POSITIVE
        constraint = v.RigConstraint(id="aim", name="Aim", target="root", bones=("arm",),
            kind=v.ConstraintKindIk(scale_y=v.ScaleYMode.NONE), globals=(channel,),
            setup={"bend_positive": 1.0}, skin_required=False)
        self.assertEqual(constraint.setup[channel], 1.0)
        wire = constraint.to_wire()
        self.assertEqual(wire["setup"], {"bendPositive": 1.0})
        self.assertEqual(wire["globals"], ["bendPositive"])
        self.assertEqual(v.RigConstraint.from_wire(wire), constraint)
        with self.factory() as runtime, runtime.blob(2**20 + 3) as blob:
            block = bytes(2**20)
            blob.append(0, block)
            blob.append(len(block), b"end")
            blob.seal()
            self.assertEqual(len(blob), len(block) + 3)
            self.assertEqual(blob.read(), block + b"end")
            self.assertEqual(blob.read(1, len(blob)), block[1:] + b"end")
            self.assertEqual(blob.read(len(block), 99), b"end")
            self.assertEqual(blob.read(len(blob)), b"")
            self.assertEqual(blob.read(len(blob) + 7), b"")
            with self.assertRaises(ValueError):
                blob.read(-1)

    def test_batch_curve_edits(self):
        from animation_cases import scene
        with self.factory() as runtime:
            session = runtime.sessions.create()
            model = scene(session)
            bone = model.bones["Head"].id
            clip = str(uuid4())
            scope = dict(clip=clip, bone=bone)
            with session.draft() as draft:
                draft.apply(v.CommandMotion(edit=v.MotionEditCreate(id=clip, name="Dense",
                    registration_id=str(uuid4()), destination=v.MotionContainerRoot())))
                scope["draft"] = draft
                exec(installed_example("animation.md", "batch-curve-edits"), scope)
            def read():
                address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip)
                return session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)[0]
            self.assertEqual(len(scope["results"]), 5)
            before = read()
            track, = before.tracks
            self.assertEqual(track.id, scope["track_id"])
            self.assertEqual(track.binding.key.bone, bone)
            self.assertEqual((track.content.initial.time, track.content.initial.value), (0, 0))
            segment, = track.content.segments
            self.assertEqual((segment.end.time, segment.end.value), (1, 20))
            self.assertEqual((segment.curve.control1, segment.curve.control2), (
                v.MotionPoint(time=.25, value=2), v.MotionPoint(time=.75, value=18)))
            end = scope["end"]

            def handles(x):
                return tuple(v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditBezierHandle(
                    end=end, handle=h, point=v.MotionPoint(time=t, value=y)))
                    for h, t, y in ((v.MotionBezierHandle.CONTROL1, .25, 6),
                                    (v.MotionBezierHandle.CONTROL2, x, 16)))
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(*handles(4))
            self.assertEqual(read(), before)
            with session.draft() as draft:
                self.assertEqual(len(draft.apply(*handles(.75))), 2)
            current = read().tracks[0]
            curve = current.content.segments[0].curve
            self.assertEqual([curve.control1.value, curve.control2.value], [6, 16])
            session.undo()
            self.assertEqual(read(), before)

    def test_hidden_slot_and_relative_drawing(self):
        part, bone, slot, first, second, left, right, skin, art = (str(uuid4()) for _ in range(9))
        choices = (v.Placeholder(id=first, name="Open"), v.Placeholder(id=second, name="Closed"))
        create = v.RigEditCreateSlot(id=slot, name="Eyes", bone=bone, placeholders=choices)
        def move(key, anchor, after):
            return v.CommandRig(edit=v.RigEditMoveDrawing(id=key, anchor=anchor, after=after))
        with self.factory() as runtime:
            session = runtime.sessions.create()
            def read(kind, key, cls):
                address = v.ObjectAddress(kind=kind, id=key)
                return session.query(v.QueryObjects(addresses=(address,))).records(cls)[0]
            with session.draft() as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(id=part, runtime_id=part, name="Actor", parent_id="", enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name="Head", length=1, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    *(v.CommandScene(edit=v.SceneEditCreate(id=k, name=k, object=v.SceneCreateMesh(), part_id=part))
                      for k in (left, right, art)),
                    v.CommandRig(edit=create),
                    v.CommandRig(edit=v.RigEditCreateSkin(id=skin, name="Face")),
                    v.CommandRig(edit=v.RigEditSetSkinMapping(skin=skin, slot=slot, placeholder=second,
                        target=v.SkinMappingTargetMesh(value=art))),
                    move(slot, left, True))
            record = read(v.ObjectKind.SLOT, slot, v.Slot)
            self.assertIsNone(record.setup_placeholder_id)
            self.assertEqual(record.placeholders, choices)
            self.assertEqual(record.draw_order, 1)
            self.assertEqual(read(v.ObjectKind.MESH, right, v.Mesh).draw_order, 2)
            with session.draft() as draft:
                draft.apply(move(right, slot, False))
            self.assertLess(read(v.ObjectKind.MESH, right, v.Mesh).draw_order, record.draw_order)
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(move(slot, art, True))
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(v.CommandRig(edit=replace(create, id=str(uuid4()), placeholders=(choices[0], choices[0]))))
            with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
                draft.apply(v.CommandRig(edit=replace(create, id=str(uuid4()), setup_placeholder_id=str(uuid4()))))
            self.assertEqual(failure.exception.code, "MISSING_SLOT_PLACEHOLDER")

    def test_documented_animation_authoring(self):
        from contextlib import redirect_stdout
        from io import StringIO
        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory, redirect_stdout(StringIO()):
            for ending in ("retime", "saved-key"):
                s = runtime.sessions.create()
                scope = dict(session=s, folder=Path(directory))
                for page, example in [
                    ("functions", "small-actor"), ("functions", "shared-turn"),
                    ("functions", "parameter-easing"),
                    ("functions", "native-amount"),
                    ("guide", "inventory"), ("guide", "function-inventory"),
                    ("animation", "discover-switches"), ("animation", "copy-switches"),
                    ("diagnostics", "explain-turn"),
                    ("functions" if ending == "retime" else "diagnostics", ending),
                ]:
                    with self.subTest(page=page, example=example):
                        exec(installed_example(page + ".md", example), scope)
                from zipzi.docs.recipes import inspect_switches, compare_motion
                self.assertEqual(len(inspect_switches(s.model)), 2)
                self.assertIsNone(compare_motion(s.model.motions["Listen"], s.model.motions["Listen"], tuple(range(91))))
                s.close(discard_modified=True)
            if self.factory is zipzi.local:
                with patch.object(sys, "argv", ["inspect.py", str(scope["changed"])]):
                    exec(installed_example("getting-started.md", "existing-project"), {})
        self.assertIn("diagnostics.md", zipzi.describe("animation.Pose.explain").format())
        self.assertNotIn("Steps[", zipzi.describe("animation.Pose.sample").signature)

    factory = staticmethod(zipzi.local)

    def test_runtime_preflight_checks_cubism_without_writing(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.preflight_export(v.ExportFormat.RUNTIME) as job:
                report = job.wait(timeout=10)
            self.assertEqual((report.format, report.source), (v.ExportFormat.RUNTIME, session.source))
            self.assertEqual(report.decision, "blocked")
            self.assertEqual([issue.code for issue in report.issues], ["EMPTY_MODEL"])
            with self.assertRaises(ValueError):
                session.preflight_export(v.ExportFormat.RUNTIME, bake=True)

    def test_spine_preflight_reads_published_and_draft_without_writing(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            before = session.info()
            with session.preflight_export(v.ExportFormat.SPINE) as ready:
                report = ready.wait(timeout=10)
                self.assertEqual((report.decision, report.source), ("ready", session.source))
                self.assertTrue(all(s.status == "passed" for s in report.stages))
                self.assertEqual(ready.wait(), report)
            with session.draft("Check untextured ring") as draft:
                points = tuple(v.Vec2(x=x,y=y) for x,y in (
                    (0,0),(1,0),(1,1),(0,1),(.25,.25),(.75,.25),(.75,.75),(.25,.75)))
                faces = tuple(face for i in range(4) for j in [(i+1)%4]
                              for face in [(i,j,j+4),(i,j+4,i+4)])
                geometry = v.MeshGeometry(vertex_ids=tuple(range(8)), positions=points, uvs=points, triangles=faces)
                draft.apply(v.CommandCreateMesh(spec=v.MeshCreateSpec(name="Ring",geometry=geometry)))
                source = v.QuerySourceDraft(value=draft.source)
                with session.preflight_export(v.ExportFormat.SPINE, source=source) as job:
                    blocked = job.wait(timeout=10)
                self.assertEqual((blocked.source, blocked.decision), (source, "blocked"))
                issues = {issue.code:issue for issue in blocked.issues}
                self.assertEqual(issues["SPINE_MESH_MULTIPLE_BOUNDARIES"].details["boundary_count"],2)
                self.assertEqual(issues["SPINE_MESH_MULTIPLE_BOUNDARIES"].object_name, "Ring")
                self.assertIn("spine_compatible=True", issues["SPINE_MESH_MULTIPLE_BOUNDARIES"].suggestion)
                self.assertIn("SPINE_MISSING_IMAGE", issues)
                self.assertIn("skipped", [s.status for s in blocked.stages])
                self.assertEqual(
                    [i.stage for i in blocked.issues],
                    ["resources", "mesh_layout"],
                )
                draft.cancel()
            self.assertEqual(session.version.revision,before["version"]["revision"])

    def test_spine_preflight_close_without_wait_skips_blob_read(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            job = session.preflight_export(v.ExportFormat.SPINE)
            try:
                deadline = time.monotonic() + 10
                while True:
                    status = runtime._call(v.OperationJob(job=job.id))
                    if status["state"] == "succeeded":
                        break
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(0.005)
                job.blob = lambda: self.fail("close() must not download the preflight blob")  # type: ignore[method-assign]
            finally:
                job.close()

    def test_bone_presets_and_spine_baking(self):
        import json
        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            clip, _ = scope['keyed_triangle'](session)
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))
            def read():
                return session.query(query).records(v.MotionClip)[0]
            track, = read().tracks
            start = v.MotionKeyRef(track_id=track.id, key_id=track.content.initial.id)
            end = v.MotionKeyRef(track_id=track.id, key_id=track.content.segments[0].end.id)
            def command(edit):
                return v.CommandMotionCurve(clip=clip, edit=edit)
            preset = v.MotionEasingPreset.EASE_IN_OUT
            report = v.MotionIntervalReport.from_wire(session.query(v.QueryMotionIntervals(
                clip=clip, keys=(start,), action=v.MotionIntervalActionEasingPreset(preset=preset))).value)
            self.assertIsNone(report.batch_error)
            self.assertIsNone(report.intervals[0].error)
            with session.draft() as draft:
                draft.apply(command(v.MotionCurveEditEasingPreset(keys=(start,), preset=preset)))
            curve = read().tracks[0].content.segments[0].curve
            self.assertIsInstance(curve, v.MotionCurveUniformCubic)
            self.assertAlmostEqual(curve.control1.time, .21)
            self.assertAlmostEqual(curve.control2.time, .29)
            self.assertEqual((curve.control1.value, curve.control2.value), (0., 1.))
            session.undo()
            self.assertEqual(read().tracks[0], track)
            session.redo()
            root = Path(folder).resolve()
            with session.save(root/'preset.zipzi') as job:
                job.wait()
            with session.open(root/'preset.zipzi') as job:
                job.wait()
            self.assertEqual(read().tracks[0].content.segments[0].curve, curve)
            with session.export(root/'strict', v.ExportFormat.SPINE) as job:
                job.wait()
            before = session.source
            with session.draft() as draft:
                draft.apply(command(v.MotionCurveEditInterpolation(keys=(start,), kind=v.MotionInterpolation.BEZIER)),
                            command(v.MotionCurveEditBezierHandle(end=end, handle=v.MotionBezierHandle.CONTROL1,
                                point=v.MotionPoint(time=.1, value=.9))))
                src = v.QuerySourceDraft(value=draft.source)
                with session.preflight_export(v.ExportFormat.SPINE, source=src) as job:
                    issues = {i.code: i for i in job.wait().issues}
                    self.assertIn('bake=True', issues['SPINE_ENCODING'].suggestion)
                with self.assertRaises(zipzi.SdkFailure) as failure:
                    with session.export(root/'blocked', v.ExportFormat.SPINE, source=src) as job:
                        job.wait()
                self.assertEqual(failure.exception.code, 'SPINE_NOT_REPRESENTABLE')
                self.assertFalse((root/'blocked').exists())
                with session.preflight_export(v.ExportFormat.SPINE, source=src, bake=True) as job:
                    self.assertEqual(job.wait().decision, 'ready')
                with session.export(root/'baked', v.ExportFormat.SPINE, source=src, bake=True) as job:
                    job.wait()
                baked = json.loads((root/'baked'/'skeleton.json').read_text())
                self.assertTrue(baked['animations'])
                draft.cancel()
            self.assertEqual(before, session.source)
            with self.assertRaises(ValueError):
                session.export(root/'wrong', v.ExportFormat.RUNTIME, bake=True)

    def test_restricted_bone_handles_accept_queried_times(self):
        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            clip, _ = scope['keyed_triangle'](session)
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))
            def read():
                return session.query(query).records(v.MotionClip)[0]
            motion = read()
            track, = motion.tracks
            start = v.MotionKeyRef(track_id=track.id, key_id=track.content.initial.id)
            end = v.MotionKeyRef(track_id=track.id, key_id=track.content.segments[0].end.id)
            def command(edit):
                return v.CommandMotionCurve(clip=clip, edit=edit)
            with session.draft() as draft:
                draft.apply(v.CommandPutMotion(value=replace(motion, restricted_beziers=True)),
                    command(v.MotionCurveEditMoveKeys(value=(v.MotionKeyMove(
                        key=end, point=v.MotionPoint(time=.3, value=1.)),))),
                    command(v.MotionCurveEditInterpolation(keys=(start,), kind=v.MotionInterpolation.BEZIER)))
            segment = read().tracks[0].content.segments[0]
            handle = segment.curve.control1
            def change(point):
                with session.draft() as draft:
                    draft.apply(command(v.MotionCurveEditBezierHandle(end=end,
                        handle=v.MotionBezierHandle.CONTROL1, point=point)))
            change(replace(handle, value=.75))
            self.assertEqual(read().tracks[0].content.segments[0].curve.control1, replace(handle, value=.75))
            with self.assertRaises(zipzi.SdkFailure) as error:
                change(replace(handle, time=.11))
            self.assertEqual(error.exception.code, 'RESTRICTED_BEZIER_TIME')
            with session.draft() as draft:
                draft.apply(command(v.MotionCurveEditEasingPreset(keys=(start,), preset=v.MotionEasingPreset.EASE)))
            self.assertTrue(read().restricted_beziers)
            self.assertIsInstance(read().tracks[0].content.segments[0].curve, v.MotionCurveUniformCubic)

    def test_documented_bone_curve_changes_only_the_candidate_until_published(self):
        from zipzi.docs import recipes

        scope = {}
        for name in ('keyed-triangle', 'check-bone-curve'):
            exec(installed_example('animation.md', name), scope)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            clip, bone = scope['keyed_triangle'](session)
            selection = v.BoneSelection(ids=(bone,))

            def pose(source=None):
                report = recipes.sample_clip_frames(session, clip, (7.5,), bones=selection, source=source)
                return report['frames'][0]['bones'][0]['world']['origin']

            before = pose()
            history = session.info()['history']['undo_steps']
            source = scope['shape_slide'](session, clip, bone)
            self.assertEqual(source, session.source)
            self.assertGreater(pose(source)[0], before[0])
            self.assertEqual(session.info()['history']['undo_steps'], history + 1)
            session.undo()
            self.assertEqual(pose(), before)
            with session.draft() as draft:
                with self.assertRaises(zipzi.SdkFailure) as last:
                    recipes.edit_bone_bezier(draft, clip, bone, v.BoneChannel.X, start_time=0.5,
                        handle=v.MotionBezierHandle.CONTROL1, point=v.MotionPoint(time=0.1, value=0.9))
                self.assertEqual(last.exception.code, 'NO_OUTGOING_INTERVAL')
                self.assertEqual(draft.state, 'ready')
                draft.cancel()
            with session.draft() as draft:
                with self.assertRaises(zipzi.SdkFailure) as invalid:
                    recipes.edit_bone_bezier(draft, clip, bone, v.BoneChannel.X, start_time=0,
                        handle=v.MotionBezierHandle.CONTROL1, point=v.MotionPoint(time=-1, value=0.9))
                self.assertEqual(invalid.exception.code, 'INVALID_MOTION_BEZIER')
                self.assertEqual(draft.state, 'ended')
            self.assertEqual(pose(), before)

    def test_documented_bone_clip_renders_preview_sequence_and_movie(self):
        scope = {'__name__': 'slide_example'}
        for name in ('keyed-triangle', 'check-bone-curve', 'render-slide', 'run-slide'):
            exec(installed_example('animation.md', name), scope)
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            capabilities = set(runtime.capabilities())
            directory = Path(folder).resolve()
            sessions = runtime.sessions.list()
            with scope['new_slide_session'](runtime) as session:
                scope['run_slide'](session, directory)
            self.assertEqual(runtime.sessions.list(), sessions)
            project = directory / 'slide.zipzi'
            with scope['new_slide_session'](runtime) as reopened:
                with reopened.open(project) as job:
                    job.wait()
                self.assertEqual(reopened.info()['path'], str(project))
            preview = directory / 'preview.png'
            self.assertEqual(preview.exists(), 'render_preview_v1' in capabilities)
            if preview.exists():
                self.assertEqual(preview.read_bytes()[:8], b'\x89PNG\r\n\x1a\n')
            sequence = directory / 'frames'
            self.assertEqual(sequence.exists(), {'render_plan_v1', 'render_frames_v1'} <= capabilities)
            if sequence.exists():
                frames = sorted(sequence.glob('*.png'))
                self.assertEqual(len(frames), 16)
                self.assertNotEqual(frames[0].read_bytes(), frames[-1].read_bytes())
            movie_path = directory / 'slide.mp4'
            self.assertEqual(movie_path.exists(), {'render_plan_v1', 'render_movie_v1'} <= capabilities)
            if movie_path.exists():
                with movie_path.open('rb') as movie:
                    self.assertEqual(movie.read(8)[4:], b'ftyp')

    def test_documented_slide_closes_its_unsaved_session_on_failure(self):
        scope = {'__name__': 'slide_example', 'zipzi': zipzi}
        exec(installed_example('animation.md', 'run-slide'), scope)
        with self.factory() as runtime:
            existing = runtime.sessions.create()
            with existing.draft() as draft:
                draft.apply(create(name='Keep'))
            before = existing.info()
            with self.assertRaisesRegex(ValueError, 'demo failed'):
                with scope['new_slide_session'](runtime) as session:
                    with session.draft() as draft:
                        draft.apply(create())
                    raise ValueError('demo failed')
            self.assertNotIn(session.id, [row['session'] for row in runtime.sessions.list()])
            self.assertEqual(existing.info(), before)

    def test_slide_with_partial_render_capabilities(self):
        scope = {'__name__': 'slide_example'}
        for name in ('keyed-triangle', 'render-slide'):
            exec(installed_example('animation.md', name), scope)
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            clip, _ = scope['keyed_triangle'](session)
            source = session.source
            supported = set(runtime.capabilities())
            for caps in (set(), {'render_preview_v1'}, {'render_plan_v1', 'render_frames_v1'},
                         {'render_plan_v1', 'render_movie_v1'}):
                with self.subTest(capabilities=caps), tempfile.TemporaryDirectory(dir=folder) as path:
                    directory = Path(path).resolve()
                    available = caps & supported
                    with patch.object(runtime, 'capabilities', return_value=tuple(available)):
                        scope['render_slide'](session, clip, source, directory)
                    self.assertEqual((directory / 'preview.png').exists(), 'render_preview_v1' in available)
                    self.assertEqual((directory / 'frames').exists(), {'render_plan_v1', 'render_frames_v1'} <= available)
                    self.assertEqual((directory / 'slide.mp4').exists(), {'render_plan_v1', 'render_movie_v1'} <= available)

    def test_clip_recipe_reports_only_blockers_and_closes_timed_out_planning(self):
        from zipzi.docs import recipes

        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            clip, _ = scope['keyed_triangle'](session)
            source = session.source
            scene = v.RenderSceneClip(clip=clip)
            settings = v.RenderSettings(fps=v.RenderRate(num=30, den=1), range=v.RenderRangeSeconds(start=0, end=0.05),
                size=v.RenderSizePixels(width=33, height=24), framing=v.RenderFramingFixedRoi(rect=(-1, -1, 2, 2)))
            output = v.RenderOutputMovie(codec=v.RenderCodec.H264, quality=v.RenderQuality.STANDARD, background=(0, 0, 0))
            path = Path(folder).resolve() / 'odd.mp4'
            with session.plan_render(scene, settings, output, source=source) as job:
                issues = job.wait().issues
            self.assertIn('FRAME_ROUNDING', [issue.code for issue in issues if not issue.blocking])
            with self.assertRaises(ValueError) as rejected:
                recipes.render_clip(session, clip, path, settings, output, source=source)
            for issue in issues:
                self.assertEqual(issue.code in str(rejected.exception), issue.blocking)
            self.assertFalse(path.exists())
            with patch.object(session, 'plan_render', wraps=session.plan_render) as planning:
                with self.assertRaisesRegex(ValueError, 'Invalid timeout'):
                    recipes.render_clip(session, clip, path, settings, output, source=source, timeout=-1)
                planning.assert_not_called()
            original_wait = zipzi.Job.wait
            timed_out_jobs = []

            def expire_poll(job, timeout=None):
                if timeout is not None:
                    timed_out_jobs.append(job)
                    raise zipzi.JobTimeout()
                return original_wait(job)

            with patch.object(zipzi.Job, 'wait', expire_poll), patch.object(session, 'render_movie') as publish:
                with self.assertRaises(zipzi.JobTimeout):
                    recipes.render_clip(session, clip, path, settings, output, source=source, timeout=0)
                publish.assert_not_called()
            job, = timed_out_jobs
            self.assertTrue(job._closed)

    def test_documented_sleeve_rig_and_weights(self):
        from zipzi.docs.recipes import create_mesh_under, read_all
        import json

        with self.factory() as runtime:
            session = runtime.sessions.create()
            part = str(uuid4())
            with session.draft() as draft:
                draft.apply(v.CommandCreatePart(value=v.Part(
                    id=part, runtime_id=part, name='Arm', parent_id='', enabled=True, draw_order=0)))
            points = tuple(v.Vec2(x=x, y=y) for x, y in ((0, 0), (10, 2), (12, 0)))
            geometry = v.MeshGeometry(vertex_ids=(10, 20, 30), positions=points, uvs=points,
                                      triangles=((10, 20, 30),))
            owner = v.ObjectAddress(kind=v.ObjectKind.PART, id=part)
            short = create_mesh_under(session, owner, 'Short sleeve', geometry)
            long = create_mesh_under(session, owner, 'Long sleeve', geometry)
            scope = dict(session=session, part_id=part, short_mesh=short, long_mesh=long)

            def sleeves():
                with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},)))) as job:
                    job.wait(timeout=10)
                    with job.blob() as blob:
                        drawables = json.loads(read_all(blob))['frames'][0]['geometry']['drawables']
                return {d['id']: d['positions'] for d in drawables if d['visible'] and d['id'] in (short, long)}

            exec(installed_example('rig.md', 'sleeve-rig'), scope)
            self.assertEqual(set(sleeves()), {short})
            exec(installed_example('rig.md', 'switch-sleeve'), scope)
            self.assertEqual(set(sleeves()), {long})
            exec(installed_example('skinning.md', 'weight-sleeve'), scope)
            self.assertEqual(sleeves()[long], [p.to_wire() for p in points])

            address = v.ObjectAddress(kind=v.ObjectKind.BONE, id=scope['forearm'])
            record, = session.query(v.QueryObjects(addresses=(address,))).records(v.rig.BoneRecord)
            shifted = replace(record.bone, setup=replace(record.bone.setup, x=14))
            with session.draft() as draft:
                draft.apply(v.CommandPutBone(bone=shifted))
            self.assertEqual([p['x'] for p in sleeves()[long]], [0, 12, 16])

    def test_batch_mesh_binding_preserves_pose_and_drawing(self):
        import json
        from zipzi.docs.recipes import observation_packets, read_all

        part, upper, arm, wrist, root, tip, slot, placeholder, bend, first, last = (str(uuid4()) for _ in range(11))
        controls = str(uuid4())
        rest = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
        wrist_setup = replace(rest, x=5)
        def bone(identity, setup, parent=None):
            return v.Bone(id=identity, name=identity, parent_id=v.SpaceParentIdBone(value=parent) if parent else None, length=8,
                          inherit=v.Inherit.NORMAL, setup=setup)
        tip_bone = bone(tip, replace(rest, x=8), root)
        forearm = bone(arm, replace(rest, x=3, rotation=12), upper)
        asset = str(uuid4())
        reference = {bend: 0.5}
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            self.assertIn('batch_mesh_binding', runtime.capabilities())
            session = runtime.sessions.create()
            with session.draft('Reference pose') as draft:
                draft.apply(
                    v.CommandCreateAsset(id=asset, name='White artwork'),
                    v.CommandCreatePart(value=v.Part(id=part, runtime_id=part, name='Actor', parent_id='',
                                                     enabled=True, draw_order=0)),
                    v.CommandCreatePart(value=v.Part(id=controls, runtime_id=controls, name='Controls',
                                                     parent_id='', enabled=True, draw_order=0)),
                    *(v.CommandCreateBone(part_id=v.PartId(value=controls if b.id in (wrist, tip) else part),
                                          bone=b) for b in (
                        bone(upper, replace(rest, x=8, y=4, rotation=35, scale_x=-2, scale_y=0.7)), forearm,
                        bone(wrist, wrist_setup, arm), bone(root, replace(rest, x=2, y=3)), tip_bone)),
                    v.CommandCreateParameter(spec=v.ParameterCreateSpec(id=bend, name='Bend', minimum=0,
                                                                       maximum=1, default_value=0)),
                    v.CommandCreateSceneBinding(value=v.SceneBinding(id=str(uuid4()), axes=(
                        v.BindingAxis(id=str(uuid4()), parameter_id=bend, samples=(
                            v.BindingSample(id=first, value=0), v.BindingSample(id=last, value=1))),),
                        track=v.SceneTrackProperties(value=v.ShapeSamples(
                            target=v.SpaceParentIdBone(value=wrist), domain=False,
                            ports={"y": "y", "rotation": "rotation"},
                            outputs={"y": v.ColumnCoordinate(values=(wrist_setup.y, 4.0)),
                                     "rotation": v.ColumnScalar(unit=v.Unit.DEGREES, values=(wrist_setup.rotation, 70))})))),
                    v.CommandRig(edit=v.RigEditCreateSlot(id=slot, bone=arm, name='Blade', placeholders=(v.Placeholder(id=placeholder, name='Blade'),), setup_placeholder_id=placeholder)),
                    v.CommandRig(edit=v.RigEditSetSlotDrawOrder(slot=slot, value=12)),
                )
                with runtime.blob(4) as upload:
                    upload.append(0, bytes([255] * 4))
                    upload.seal()
                    draft.replace_image_blob(asset, upload, width=1, height=1)
            def mesh(owner, kind, coords):
                points = tuple(v.Vec2(x=x, y=y) for x, y in coords)
                geo = v.MeshGeometry(vertex_ids=(10, 30, 50), positions=points, uvs=points, triangles=((10, 30, 50),))
                with session.draft() as draft:
                    result, = draft.apply(v.CommandCreateMeshUnder(under=v.ObjectAddress(kind=kind, id=owner),
                        spec=v.MeshCreateSpec(name='Layer', geometry=geo, texture_asset_id=asset)))
                return result['created']
            blade = mesh(slot, v.ObjectKind.SLOT, [(5, 2), (13, 2), (12, 3)])
            hilt = mesh(arm, v.ObjectKind.BONE, [(5, 2), (5, 3), (4, 3)])
            hair = mesh(root, v.ObjectKind.BONE, [(0, 0), (8, 2), (16, 0)])
            ids = (blade, hilt, hair)
            scope = dict(session=session, blade=blade, hilt=hilt, wrist=wrist, root=root, tip=tip,
                         hair=hair, reference=reference, root_vertex=10, tip_vertex=50)

            def meshes():
                addresses = tuple(v.ObjectAddress(kind=v.ObjectKind.MESH, id=m) for m in ids)
                return session.query(v.QueryObjects(addresses=addresses)).records(v.Mesh)
            def drawing():
                return tuple(session.query(v.QueryCollection(kind=k, offset=0, limit=10)).value
                             for k in (v.ObjectKind.SLOT, v.ObjectKind.SKIN))
            def frame(values):
                request = v.SampleRequest(input=v.SampleInputParameters(values=(values,)), bones=v.BoneSelection())
                with session.samples(request) as job:
                    job.wait()
                    with job.blob() as blob:
                        return json.loads(read_all(blob))['frames'][0]
            def positions(observed):
                return {d['id']: d['positions'] for d in observed['geometry']['drawables']}
            def close_point(a, b):
                for axis in ('x', 'y'):
                    self.assertAlmostEqual(a[axis], b[axis], places=4)

            original, before, relations = meshes(), positions(frame(reference)), drawing()
            source = session.source
            rigid = v.CommandBindMeshes(meshes=(blade, hilt), target=v.MeshBindTargetRigid(bone=wrist),
                                        parameter_values=reference)
            with session.draft() as draft:
                draft.apply(rigid)
                draft.cancel()
            weighted = v.CommandBindMeshes(meshes=(hair, str(uuid4())), target=v.MeshBindTargetWeighted(bones=(root, tip)),
                                           parameter_values=reference)
            with self.assertRaises(zipzi.SdkFailure) as error, session.draft() as draft:
                draft.apply(rigid)
                draft.apply(weighted)
            self.assertEqual(error.exception.code, 'MISSING_MESH')
            self.assertEqual(session.source, source)
            self.assertEqual(meshes(), original)
            exec(installed_example('skinning.md', 'bind-sword-and-hair'), scope)
            bound = meshes()
            self.assertEqual([m.part_id for m in bound], [part] * 3)
            self.assertEqual([m.parent_id for m in bound],
                             [v.SpaceParentIdBone(value=wrist)] * 2 + [v.SpaceParentIdBone(value=root)])
            self.assertEqual(bound[2].parent_id, original[2].parent_id)
            self.assertEqual(bound[2].base_positions, original[2].base_positions)
            for actual, expected in zip(bound[2].skinning.reference, (2, 3, 1, 0, 0, 1), strict=True):
                self.assertAlmostEqual(actual, expected, places=12)
            self.assertEqual(drawing(), relations)
            after = positions(frame(reference))
            for m in ids:
                for a, b in zip(before[m], after[m], strict=True):
                    close_point(a, b)
            session.undo()
            self.assertEqual(meshes(), original)
            session.redo()
            self.assertEqual(meshes(), bound)

            # A weighted edit under a rigid parent preserves both sources.
            with session.draft("Add weights to the blade") as draft:
                draft.apply(v.CommandBindMeshes(meshes=(blade,),
                    target=v.MeshBindTargetWeighted(bones=(root, tip)), parameter_values=reference))
            weighted_blade = meshes()[0]
            self.assertEqual(weighted_blade.parent_id, v.SpaceParentIdBone(value=wrist))
            self.assertEqual(len(weighted_blade.skinning.reference), 6)
            self.assertEqual(weighted_blade.base_positions, bound[0].base_positions)
            for a, b in zip(before[blade], positions(frame(reference))[blade], strict=True):
                close_point(a, b)
            session.undo()
            self.assertEqual(meshes(), bound)

            raised = frame({bend: 1})
            hand = next(b['world'] for b in raised['bones'] if b['bone_id'] == wrist)
            grip = dict(zip(('x', 'y'), hand['origin']))
            for m in (blade, hilt):
                close_point(positions(raised)[m][0], grip)
            self.assertNotEqual(positions(raised)[blade][1], after[blade][1])

            exec(installed_example('skinning.md', 'inspect-and-pin-hair'), scope)
            auto = [next(i['weight'] for i in vertex['influences'] if i['bone_id'] == tip)
                    for vertex in scope['vertices']]
            self.assertLess(auto[0], auto[1])
            with session.draft('Bend the hair tip') as draft:
                draft.apply(v.CommandPutBone(bone=replace(tip_bone, setup=replace(tip_bone.setup, rotation=90))))
            bent = positions(frame(reference))
            close_point(bent[hair][0], before[hair][0])
            close_point(bent[hair][2], {'x': 10, 'y': 11})
            if 'gpu_observation' in runtime.capabilities():
                view = v.ObservationView(width=64, height=64, roi=(0, 0, 20, 16),
                                         skin_weights=v.ObservationSkinWeights(mesh_id=hair, bone_id=tip))
                with session.observe(scope['pose'], view) as job:
                    job.wait()
                    with job.blob() as blob:
                        (header, png), = observation_packets(read_all(blob))
                self.assertEqual((header['skin_weights']['min_weight'], header['skin_weights']['max_weight']), (0, 1))
                self.assertTrue(png.startswith(b'\x89PNG'))

            from fk_pose import check_arm_pose
            sample_fk = check_arm_pose(self, session, installed_example('rig.md', 'key-arm-pose'),
                                       forearm, wrist, bend, blade)
            keyed = sample_fk()
            final_meshes = meshes()
            path = Path(folder).resolve() / 'bound.zipzi'
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            self.assertEqual(meshes(), final_meshes)
            self.assertEqual(drawing(), relations)
            self.assertEqual(positions(frame(reference)), bent)
            self.assertEqual(sample_fk()['bones'], keyed['bones'])
            self.assertEqual(positions(sample_fk()), positions(keyed))

    def test_service_generates_detached_geometry_then_draft_publishes_it(self):
        alpha = bytes(255 if 8 <= x < 56 and 8 <= y < 56 else 0
                      for y in range(64) for x in range(64))
        settings = dict(edge_spacing=12, interior_spacing=12)
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            self.assertIn('editor_mesh_generate_job', runtime.capabilities())
            edges = runtime.generate_mesh(64, 64, alpha=alpha, settings=settings, stage='edges')
            session = runtime.sessions.create()
            before = session.info()
            self.assertNotIn('editor_mesh_generate', runtime.capabilities())
            for edge_mode in ('single', 'double', 'triple'):
                self.assertTrue(runtime.generate_mesh(64, 64, alpha=alpha,
                    settings=settings, edge_mode=edge_mode).triangles)
            for algorithm in ('graded_poisson', 'simple_triangles', 'adaptive_quadtree',
                              'triangle_fractal', 'contour_paving'):
                options = dict(settings, fill_algorithm=algorithm)
                mesh = runtime.generate_mesh(64, 64, alpha=alpha, settings=settings, fill_algorithm=algorithm)
                self.assertTrue(mesh.triangles)
                self.assertEqual(mesh, runtime.generate_mesh(64, 64, alpha=alpha, settings=options))
                interior = runtime.generate_mesh(64, 64, settings=options, stage='interior', geometry=edges)
                self.assertTrue(set(edges.vertex_ids).issubset(interior.vertex_ids))
            square = tuple(v.Vec2(x=x, y=y) for x, y in ((0, 0), (1, 0), (1, 1), (0, 1)))
            quad = v.MeshGeometry(vertex_ids=(0, 1, 2, 3), positions=square, uvs=square,
                                  triangles=((0, 1, 2), (0, 2, 3)))
            self.assertEqual(runtime.generate_mesh(2, 2, stage='interior',
                geometry=quad, settings={'max_vertices': 4}), quad)
            with self.assertRaises(zipzi.SdkFailure) as limit:
                runtime.generate_mesh(2, 2, stage='interior',
                    geometry=quad, settings={'max_vertices': 3})
            self.assertEqual(limit.exception.code, 'MESH_GENERATION_LIMIT')
            for field in ('edge_spacing', 'interior_spacing', 'wrap'):
                with self.assertRaises(zipzi.SdkFailure) as error:
                    runtime.generate_mesh(64, 64, alpha=alpha, settings=dict(settings, **{field: 0 if field != 'wrap' else -1}))
                self.assertEqual(error.exception.code, 'INVALID_ARGUMENT')
            self.assertEqual(session.info(), before)
            mesh_id = str(uuid4())
            with session.draft('Generated mesh') as draft:
                draft.apply(v.CommandCreateMesh(spec=v.MeshCreateSpec(id=mesh_id, name='Generated', geometry=mesh)))
            item = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH,id=mesh_id),))).value['records'][0]['value']
            authored = v.Mesh.from_wire(item)
            self.assertEqual(authored.vertex_ids, mesh.vertex_ids)
            self.assertEqual(authored.base_positions, mesh.positions)
            self.assertEqual(authored.triangles, mesh.triangles)
            self.assertEqual(session.info()['history']['undo_steps'], 1)

            path = Path(folder).resolve() / 'generated.zipzi'
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),))
            self.assertEqual(session.query(query).records(v.Mesh), (authored,))

    def test_psd_layer_mesh_preview_and_apply(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            help_text = zipzi.describe('Runtime.generate_mesh').format()
            for option in ('edges', 'interior', 'full', 'double', 'contour_paving'):
                self.assertIn(option, help_text)
            layers = session.query(v.QueryCollection(kind=v.ObjectKind.MESH, offset=0, limit=16)).records(v.Mesh)
            original = layers[0]
            scope = dict(session=session, mesh_id=original.id, chosen_fill='graded_poisson')
            exec(installed_example('guide.md', 'preview-layer-topology'), scope)
            saved, = session.query(scope['query']).records(v.Mesh)
            self.assertEqual(saved, scope['previews'][scope['chosen_fill']])
            self.assertTrue(set(saved.vertex_ids).isdisjoint(original.vertex_ids))
            self.assertTrue(saved.triangles)
            lo, _, hi, _ = original.base_positions
            for uv, point in zip(saved.uvs, saved.base_positions, strict=True):
                self.assertAlmostEqual(point.x, lo.x + (hi.x - lo.x) * uv.x, places=5)
                self.assertAlmostEqual(point.y, lo.y + (hi.y - lo.y) * (1.0 - uv.y), places=5)
            self.assertEqual(session.info()['history']['undo_steps'], 1)
            session.undo()
            self.assertEqual(session.query(scope['query']).records(v.Mesh), (original,))

    def test_psd_outpaint_keeps_rig_and_model_coordinates(self):
        from zipzi.docs.recipes import outpaint_psd_layer

        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            page = session.query(v.QueryMeshSummaries(offset=0, limit=1))
            summary, = page.value['records']
            info = summary['value']
            self.assertTrue(info['part_id'])
            mesh = info['id']
            root = str(uuid4())
            with session.draft('Rig imported layer') as draft:
                draft.apply(
                    v.CommandCreateBone(
                        part_id=v.PartId(value=info['part_id']),
                        bone=v.Bone(id=root, name='Root', length=1, inherit=v.Inherit.NORMAL,
                                    setup=v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1,
                                                      shear_x=0, shear_y=0))),
                    v.CommandBindMeshes(meshes=(mesh,), parameter_values={},
                                        target=v.MeshBindTargetWeightedChain(bones=(root,), sigma=1)),
                )
            with session.draft('Outpaint the layer') as draft:
                outpaint_psd_layer(session, draft, mesh, bytes([255, 20, 30, 255]) * 16,
                                   margins=(1, 1, 1, 1), settings={'outer_margin': 0})
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
            layer, = session.query(query).records(v.Mesh)
            self.assertTrue(layer.skinning.vertices)
            for vertex in layer.skinning.vertices:
                self.assertAlmostEqual(sum(i.bind.weight for i in vertex.influences), 1.0)
            x0, y0, x1, y1 = info['base_bounds']
            for uv, point in zip(layer.uvs, layer.base_positions, strict=True):
                self.assertAlmostEqual(point.x, x0 - 1 + (x1 - x0 + 2) * uv.x, places=5)
                self.assertAlmostEqual(point.y, y0 - 1 + (y1 - y0 + 2) * (1.0 - uv.y), places=5)
            self.assertLess(min(p.x for p in layer.base_positions), x0)
            self.assertGreater(max(p.x for p in layer.base_positions), x1)
            with session.image_blob(layer.texture_asset_id.object_id, source=session.source) as image:
                self.assertEqual((image.info['width'], image.info['height']), (4, 4))

    def test_psd_outpaint_discards_remesh_if_image_replacement_is_rejected(self):
        from zipzi.docs.recipes import outpaint_psd_layer

        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            page = session.query(v.QueryMeshSummaries(offset=0, limit=1))
            mesh = page.value['records'][0]['address']['id']
            with session.draft('Outpaint') as draft:
                replace_image_blob = draft.replace_image_blob

                def replace_after_release(asset, blob, **dimensions):
                    blob.close()
                    replace_image_blob(asset, blob, **dimensions)

                with patch.object(draft, 'replace_image_blob', side_effect=replace_after_release):
                    with self.assertRaises(zipzi.SdkFailure) as failure:
                        outpaint_psd_layer(session, draft, mesh, bytes([255, 20, 30, 255]) * 16,
                                           margins=(1, 1, 1, 1), settings={'outer_margin': 0})
                self.assertEqual(failure.exception.code, 'BLOB_NOT_FOUND')
                self.assertEqual(draft.state, 'ended')
            self.assertEqual(session.source, page.source)

    def test_psd_outpaint_above_full_mesh_query_limit(self):
        from zipzi.docs.recipes import outpaint_psd_layer, read_all

        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            row = session.query(v.QueryMeshSummaries(offset=0, limit=1)).value['records'][0]['value']
            mesh, asset = row['id'], row['texture_asset_id']['object_id']
            bones = tuple(str(uuid4()) for _ in range(32))
            rgba = bytes([255, 20, 30, 255]) * 16
            with session.draft('Rig and outpaint dense layer') as draft:
                draft.apply(v.CommandRectangleGrid(mesh=mesh, columns=52, rows=52))
                for i, bone in enumerate(bones):
                    draft.apply(v.CommandCreateBone(
                        part_id=v.PartId(value=row['part_id']),
                        bone=v.Bone(id=bone, name='Bone', length=1, inherit=v.Inherit.NORMAL,
                                    setup=v.BoneLocal(x=i, y=0, rotation=0, scale_x=1, scale_y=1,
                                                      shear_x=0, shear_y=0))))
                draft.apply(v.CommandBindMeshes(meshes=(mesh,), parameter_values={},
                                                target=v.MeshBindTargetWeighted(bones=bones)))
                query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
                with self.assertRaises(zipzi.SdkFailure) as too_large:
                    draft.query(query)
                self.assertEqual(too_large.exception.code, 'RESOURCE_LIMIT')
                first_fresh = draft.query(v.QueryMeshRemeshSource(mesh=mesh)).value['next_vertex_id']
                self.assertGreaterEqual(first_fresh, 1600)
                outpaint_psd_layer(session, draft, mesh, rgba, margins=(1, 1, 1, 1), settings={'outer_margin': 0})
                layer, = draft.query(query).records(v.Mesh)
                self.assertGreaterEqual(min(layer.vertex_ids), first_fresh)
                self.assertEqual(len(layer.skinning.vertices), len(layer.vertex_ids))
            with session.image_blob(asset, source=session.source) as pixels:
                self.assertEqual((pixels.info['width'], pixels.info['height']), (4, 4))
                self.assertEqual(read_all(pixels), rgba)
            session.undo()
            with session.image_blob(asset, source=session.source) as pixels:
                self.assertEqual((pixels.info['width'], pixels.info['height']), (2, 2))

    def test_remesh_preserves_hole_and_separate_island(self):
        from zipzi.docs.recipes import psd_layer_remesh
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            layer, = session.query(v.QueryCollection(kind=v.ObjectKind.MESH, offset=0, limit=1)).records(v.Mesh)
            other = str(uuid4())
            size = 128
            rgba = bytearray()
            for y in range(size):
                for x in range(size):
                    ring = 24 < math.hypot(x-48, y-64) < 41
                    island = 99 < x < 118 and 54 < y < 75
                    rgba.extend((255, 255, 255, 255 if ring or island else 0))
            with session.draft() as draft, runtime.blob(len(rgba)) as upload:
                upload.append(0, bytes(rgba))
                upload.seal()
                draft.replace_image_blob(layer.texture_asset_id.object_id, upload, width=size, height=size)
                draft.apply(v.CommandCreateMesh(spec=v.MeshCreateSpec(id=other, name='Second layer',
                    geometry=v.MeshGeometry(vertex_ids=layer.vertex_ids, positions=layer.base_positions,
                                            uvs=layer.uvs, triangles=layer.triangles))))
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=layer.id),))
            path = Path(folder).resolve() / 'ring.zipzi'
            compatible = psd_layer_remesh(session, layer.id, source=session.source, settings={},
                                          spine_compatible=True)
            with session.draft() as draft:
                draft.apply(compatible)
                src = v.QuerySourceDraft(value=draft.source)
                with session.preflight_export(v.ExportFormat.SPINE, source=src) as job:
                    issues = job.wait().issues
                    self.assertFalse(any(i.stage == 'mesh_layout' and i.object_id == layer.id for i in issues))
                draft.cancel()
            for stage in ('full', 'interior'):
                command = psd_layer_remesh(session, layer.id, source=session.source, stage=stage,
                    settings=dict(fill_algorithm='simple_triangles', edge_spacing=6, interior_spacing=10))
                if stage == 'full':
                    before = session.source
                    invalid = replace(command.geometry, triangles=((1, 1, 1),))
                    with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                        draft.apply(command, v.CommandRemesh(mesh=other, geometry=invalid))
                    self.assertEqual(session.source, before)
                    self.assertEqual(session.query(query).records(v.Mesh), (layer,))
                with session.draft() as draft:
                    draft.apply(command)
                with session.save(path if stage == 'full' else None) as job:
                    job.wait()
                with session.open(path) as job:
                    job.wait()
                mesh, = session.query(query).records(v.Mesh)
                self.assertEqual(mesh.triangles, command.geometry.triangles)
                self.assertEqual(mesh.uvs, command.geometry.uvs)
                points = dict(zip(mesh.vertex_ids, mesh.uvs))
                def covered(x, y):
                    for triangle in mesh.triangles:
                        sides = []
                        for i in range(3):
                            a, b = points[triangle[i-1]], points[triangle[i]]
                            sides.append((b.x-a.x)*(y/size-a.y) - (b.y-a.y)*(x/size-a.x))
                        if min(sides) >= 0 or max(sides) <= 0:
                            return True
                    return False
                self.assertFalse(covered(48, 64))
                self.assertTrue(covered(17, 64))
                self.assertTrue(covered(108, 64))
                self.assertFalse(covered(94, 64))
                with self.assertRaises(zipzi.SdkFailure) as failure:
                    psd_layer_remesh(session, layer.id, source=session.source, stage='interior',
                                     settings={}, spine_compatible=True)
                self.assertEqual(failure.exception.code, 'MESH_GENERATION_FAILED')

    def test_interior_remesh_keeps_animated_vertices(self):
        import json
        from zipzi.docs.recipes import psd_layer_remesh, read_all

        clip, track, key = (str(uuid4()) for _ in range(3))
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                job.wait()
            layer, = session.query(v.QueryCollection(kind=v.ObjectKind.MESH, offset=0, limit=1)).records(v.Mesh)
            pixels = bytes(c for y in range(64) for x in range(64) for c in
                           (255, 255, 255, 255 if 8 <= x < 56 and 8 <= y < 56 else 0))
            with session.draft('Animate a corner') as draft, runtime.blob(len(pixels)) as blob:
                blob.append(0, pixels)
                blob.seal()
                draft.replace_image_blob(layer.texture_asset_id.object_id, blob, width=64, height=64)
                draft.apply(v.CommandMotion(edit=v.MotionEditCreate(id=clip, name='Bend',
                                registration_id=str(uuid4()), destination=v.MotionContainerRoot())),
                            v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteMeshDeformKey(
                                track_id=track, key_id=key, time=0.4, mesh=layer.id,
                                vertex_id=layer.vertex_ids[0], offset=v.Vec2(x=0.25, y=-0.5))))
            source = session.source
            def candidate(stage):
                return psd_layer_remesh(session, layer.id, source=source, settings={'interior_spacing': 12}, stage=stage)
            def sample():
                request = v.SampleRequest(input=v.SampleInputClip(clip=clip, unit=v.MotionTimeUnit.SECONDS, times=(0.4,)),
                                          skin_weights=v.SampleSkinWeights(mesh_id=layer.id, vertex_ids=layer.vertex_ids))
                with session.samples(request) as job:
                    job.wait()
                    with job.blob() as blob:
                        return json.loads(read_all(blob))['frames'][0]['skin_weights']['vertices']
            before = sample()
            with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
                draft.apply(candidate('full'))
            self.assertEqual(failure.exception.code, 'VERTEX_REFERENCED')
            self.assertEqual(session.source, source)
            with session.draft('Keep the animated contour') as draft:
                draft.apply(candidate('interior'))
            mesh, = session.query(v.QueryCollection(kind=v.ObjectKind.MESH, offset=0, limit=1)).records(v.Mesh)
            self.assertLess(set(layer.vertex_ids), set(mesh.vertex_ids))
            keys = session.query(v.QueryMotionKeys(clip=clip, track=track, offset=0, limit=1))
            self.assertEqual(keys.value['records'][0]['value']['id'], key)
            self.assertEqual(sample(), before)

    def test_island_binding_and_weight_cleanup(self):
        import json
        from itertools import batched
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        mesh = case['mesh']
        left, right = (cmd['bone']['id'] for cmd in case['setup'] if cmd['command'] == 'create_bone')
        vertices = (42, 7, 99, 21, 8, 13)
        points = ((0, 0), (2, 0), (0, 2), (8, 0), (10, 0), (8, 2))
        geometry = case['setup'][5]['spec']['geometry']
        geometry.update(vertex_ids=vertices, triangles=(vertices[:3], vertices[3:]),
                        positions=[dict(x=x, y=y) for x, y in points],
                        uvs=[dict(x=x/10, y=y/2) for x, y in points])
        query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))

        def command(edit):
            return v.CommandEditMeshBinding(mesh=mesh, edit=edit)

        with self.factory() as runtime:
            self.assertIn('mesh_island_weights_v1', runtime.capabilities())
            session = runtime.sessions.create()
            def rows():
                return session.query(query).records(v.Mesh)[0].skinning.vertices
            with session.draft() as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup'] if c['command'] != 'set_mesh_skinning'),
                            command(v.MeshBindingEditBind(bones=(left, right))))
            before = rows()
            for i, row in enumerate(before):
                self.assertEqual([i.bind.bone_id for i in row.influences], [left, right])
                active = [(v.bind.bone_id, v.bind.weight) for v in row.influences if v.bind.weight > 0]
                self.assertEqual(active, [(left if i < 3 else right, 1.0)])
            def posed_positions(draft):
                source = v.QuerySourceDraft(value=draft.source)
                with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},))), source=source) as job:
                    job.wait()
                    with job.blob() as blob:
                        frame = json.loads(blob.read(0, blob.length))['frames'][0]
                return next(d['positions'] for d in frame['geometry']['drawables'] if d['id'] == mesh)
            with session.draft('Paint across islands in the binding pose') as draft:
                draft.apply(v.CommandAdjustMeshWeights(mesh=mesh, bone=right, updates=((7, 0.25),)))
                self.assertEqual(posed_positions(draft)[1], {'x': 2.0, 'y': 0.0})
                draft.cancel()
            with session.draft('Lift only the left leg') as draft:
                bone = v.Bone.from_wire(case['setup'][1]['bone'])
                draft.apply(v.CommandPutBone(bone=replace(bone, setup=replace(bone.setup, y=5.))))
                posed = posed_positions(draft)
                for i, (actual, (x, y)) in enumerate(zip(posed, points, strict=True)):
                    self.assertAlmostEqual(actual['x'], x, places=6)
                    self.assertAlmostEqual(actual['y'], y + (5 if i < 3 else 0), places=6)
                draft.cancel()
            with session.draft() as draft:
                draft.apply(command(v.MeshBindingEditAutoIslands(seeds=(7,), bones=(left, right))))
            override = rows()
            self.assertEqual(override[3:], before[3:])
            for row in override[:3]:
                self.assertEqual({i.bind.bone_id for i in row.influences if i.bind.weight > 0}, {left, right})
            for edit in (v.MeshBindingEditPrune(vertices=vertices[:3], threshold=0.25),
                         v.MeshBindingEditPrune(vertices=vertices[:3], max_influences=1)):
                with self.subTest(edit=edit), session.draft() as draft:
                    draft.apply(command(edit))
                    pruned = draft.query(query).records(v.Mesh)[0].skinning.vertices
                    for row in pruned[:3]:
                        self.assertEqual([(i.bind.bone_id, i.bind.weight) for i in row.influences], [(left, 1.)])
                    self.assertEqual(pruned[3:], before[3:])
                    draft.cancel()
            with session.draft() as draft:
                draft.apply(command(v.MeshBindingEditPrune(vertices=vertices[:3], threshold=1.,
                                                           max_influences=1, restrict_to_bones=(right,))))
            cleaned = rows()
            self.assertEqual(cleaned[3:], before[3:])
            for old, new in zip(override[:3], cleaned[:3], strict=True):
                keep = next(i for i in old.influences if i.bind.bone_id == right)
                self.assertEqual(new.influences, (replace(keep, bind=replace(keep.bind, weight=1.0)),))
            for edit, code in [(v.MeshBindingEditPrune(restrict_to_bones=(left,)), 'NO_ELIGIBLE_BONE_WEIGHT'),
                               (v.MeshBindingEditPrune(max_influences=0), 'INVALID_WEIGHT_INPUT'),
                               (v.MeshBindingEditAutoIslands(seeds=(12345,), bones=(left,)), 'MISSING_VERTEX')]:
                with self.assertRaises(zipzi.SdkFailure) as error, session.draft() as draft:
                    draft.apply(command(edit))
                self.assertEqual(error.exception.code, code)
                self.assertEqual(rows(), cleaned)
            session.undo()
            self.assertEqual(rows(), override)
            with session.draft('Keep the strongest bone on each leg') as draft:
                draft.apply(command(v.MeshBindingEditPrune(max_influences=1)))
            with tempfile.TemporaryDirectory() as directory:
                destination = Path(directory) / 'legs'
                with session.export(destination, v.ExportFormat.SPINE) as job:
                    self.assertTrue(job.wait()['receipt']['published'])
                skeleton = json.loads((destination / 'skeleton.json').read_text())
            attachments = skeleton['skins'][0]['attachments']
            self.assertEqual(set(attachments), {slot['name'] for slot in skeleton['slots']})
            islands = [attachment for slot in attachments.values() for attachment in slot.values()]
            self.assertEqual(len(attachments), 2)
            self.assertEqual(len(islands), 2)
            # Identify each leg by its source UVs, independently of slot and vertex order.
            islands.sort(key=lambda island: min(island['uvs'][::2]))
            self.assertLess(max(islands[0]['uvs'][::2]), min(islands[1]['uvs'][::2]))
            for island, bone_name in zip(islands, ('Bone0', 'Bone1'), strict=True):
                self.assertEqual(sorted(island['triangles']), [0, 1, 2])
                packed = island['vertices']
                self.assertEqual(len(packed), 15)
                for count, bone, _x, _y, weight in batched(packed, 5, strict=True):
                    self.assertEqual((count, skeleton['bones'][bone]['name'], weight), (1, bone_name, 1.))

    def test_sparse_bone_weight_commands(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        with self.factory() as runtime:
            self.assertIn('mesh_binding_edits', runtime.capabilities())
            session = runtime.sessions.create()
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=case['mesh']),))
            def binding():
                mesh, = session.query(query).records(v.Mesh)
                return mesh.skinning
            def points():
                with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},)))) as job:
                    job.wait()
                    with job.blob() as blob:
                        geometry = json.loads(blob.read(0, blob.length))['frames'][0]['geometry']
                return next(m['positions'] for m in geometry['drawables'] if m['id'] == case['mesh'])
            def check_pose():
                for actual, expected in zip(points(), case['positions'], strict=True):
                    for axis in ('x','y'):
                        self.assertAlmostEqual(actual[axis], expected[axis], places=6)
            with session.draft('Sparse fixture') as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup']))
            original = binding()
            sole, pair = original.vertices[:2]
            brush = v.CommandAdjustMeshWeights(mesh=case['mesh'], bone=pair.influences[0].bind.bone_id,
                                               updates=((pair.vertex_id, 0.75),))
            with session.draft('Release pinned vertex') as draft:
                draft.apply(brush)
                skin = draft.query(query).records(v.Mesh)[0].skinning
                expected = tuple(replace(i, bind=replace(i.bind, weight=w))
                                 for i, w in zip(pair.influences, (0.75, 0.25), strict=True))
                self.assertEqual(skin.vertices[1].influences, expected)
                draft.cancel()
            with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
                draft.apply(replace(brush, updates=(*brush.updates, (sole.vertex_id, 0.5))))
            self.assertEqual(failure.exception.code, 'WEIGHT_REMAINDER_UNASSIGNED')
            self.assertEqual(binding(), original)
            with session.draft('Paint') as draft:
                draft.apply(v.Command.from_wire(case['paint']))
            painted = binding()
            check_pose()
            sparse, stored, untouched = painted.vertices
            self.assertEqual(untouched, original.vertices[2])
            self.assertEqual((sparse.influences[1].id, sparse.influences[1].bind.local), (0, v.Vec2(x=0, y=0)))
            self.assertEqual((stored.influences[1].id, stored.influences[1].bind.local), (13, v.Vec2(x=2, y=4)))
            self.assertEqual(sparse.influences[1].bind.weight, stored.influences[1].bind.weight)
            with session.draft('Update') as draft:
                draft.apply(v.CommandEditMeshBinding(mesh=case['mesh'], edit=v.MeshBindingEditUpdate()))
            check_pose()
            self.assertEqual(binding().vertices[0].influences[1].bind.local, v.Vec2(x=-3, y=0))
            session.undo()
            self.assertEqual(binding(), painted)
            session.undo()
            self.assertEqual(binding(), original)
            mesh_before = session.query(query).records(v.Mesh)[0]
            positions = points()
            with session.draft('Move posed vertices by stable ID') as draft:
                draft.apply(v.CommandSetMeshSkinning(mesh=case['mesh'],
                    binding=replace(original, vertices=tuple(reversed(original.vertices)))),
                    v.CommandDisplaceMeshPose(parameter_values={}, targets=(
                        v.MeshPoseDisplacement(mesh=case['mesh'], target=v.ShapeTargetBase(),
                            updates=((99, v.Vec2(x=-1, y=0)), (42, v.Vec2(x=2, y=-1)))),)))
            moved = points()
            self.assertEqual(moved[0], {'x': positions[0]['x'] + 2, 'y': positions[0]['y'] - 1})
            self.assertEqual(moved[1], positions[1])
            self.assertAlmostEqual(moved[2]['x'] - positions[2]['x'], -1, places=6)
            self.assertEqual(moved[2]['y'], positions[2]['y'])
            session.undo()
            self.assertEqual(session.query(query).records(v.Mesh)[0], mesh_before)
            clip_id = case['packed_setup'][-1]['value']['id']
            export_query = v.QueryParameterExportDiagnostics()
            with session.draft('Packed attachment') as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['packed_setup']))
                rows = [v.ParameterExportDiagnostic.from_wire(row) for row in draft.query(export_query).value]
                self.assertTrue(any(r.resource_id == clip_id and r.code == 'SKELETAL_MOTION_NOT_REPRESENTABLE'
                                    and r.introduced for r in rows))
            self.assertFalse(any(r['introduced'] for r in session.query(export_query).value))
            with session.draft('Update packed layout') as draft:
                draft.apply(v.CommandEditMeshBinding(mesh=case['mesh'], edit=v.MeshBindingEditUpdate()))
            packed = binding()
            with session.draft('Prune animated weights') as draft:
                draft.apply(v.CommandEditMeshBinding(mesh=case['mesh'], edit=v.MeshBindingEditPrune(max_influences=1)))
                cleaned = draft.query(query).records(v.Mesh)[0].skinning
                for old, new in zip(packed.vertices, cleaned.vertices, strict=True):
                    self.assertEqual([(i.id, i.bind.bone_id) for i in new.influences],
                                     [(i.id, i.bind.bone_id) for i in old.influences])
                    self.assertEqual([i.bind.weight for i in new.influences if i.bind.weight > 0.], [1.])
                draft.cancel()
            deps = v.BoneDependencyReport.from_wire(session.query(v.QueryBoneReparentDependencies(
                bone=case['setup'][1]['bone']['id'])).value)
            affected = [node.id for node in deps.affected]
            self.assertIn(case['mesh'], affected)
            self.assertEqual(affected.count(case['packed_setup'][-1]['value']['id']), 1)
            before = session.query(query)
            with self.assertRaises(zipzi.SdkFailure) as error, session.draft('Auto') as draft:
                draft.apply(v.CommandEditMeshBinding(mesh=case['mesh'],edit=v.MeshBindingEditAuto(vertices=(42,))))
            self.assertEqual(error.exception.code, 'ATTACHMENT_INFLUENCE_LAYOUT_IN_USE')
            self.assertEqual(session.query(query), before)


    def test_texture_padding_and_parameter_keyforms_are_atomic(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        mesh = case['mesh']
        asset = next(c['id'] for c in case['setup'] if c['command'] == 'create_asset')
        parameter = str(uuid4())
        query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup'] if c['command'] != 'set_mesh_skinning'),
                            create(parameter))
            p, = session.query(v.QueryObjects(addresses=(v.ObjectAddress(
                kind=v.ObjectKind.PARAMETER, id=parameter),))).records(v.Parameter)
            self.assertIsNone(session.query(v.QueryParameterRuntimeId(runtime_id=p.runtime_id, except_=p.id)).value)
            with self.assertRaises(zipzi.SdkFailure) as duplicate:
                session.query(v.QueryParameterRuntimeId(runtime_id=p.runtime_id))
            self.assertEqual(duplicate.exception.code, 'DUPLICATE_RUNTIME_ID')
            with session.draft() as draft:
                display = v.DisplayInfo.from_wire(draft.query(v.QueryMetadata()).value['display_info'])
                unresolved = v.CdiParameterEntryUnresolved(runtime_id='Unmapped', name='External', extensions={})
                draft.apply(v.CommandDisplayInfo(value=replace(display, parameters=(*(display.parameters or ()), unresolved))))
            with self.assertRaises(zipzi.SdkFailure) as conflict:
                session.query(v.QueryParameterRuntimeId(runtime_id='Unmapped', except_=p.id))
            self.assertEqual(conflict.exception.code, 'DUPLICATE_RUNTIME_ID')
            def record():
                return session.query(query).records(v.Mesh)[0]
            def pixels():
                with session.image_blob(asset) as blob:
                    return blob.read(0, blob.length)
            original = record()
            pad = v.CommandPadMeshTexture(mesh=mesh, margins=(1, 2, 2, 0))
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(pad, v.CommandPadMeshTexture(mesh=mesh, margins=(0, 0, 20000, 0)))
            self.assertEqual((record(), pixels()), (original, bytes([255]) * 4))
            with session.draft() as draft:
                draft.apply(pad)
            self.assertEqual(pixels(), bytes(36) + bytes([255]) * 4 + bytes(8))
            self.assertEqual(record().base_positions, original.base_positions)
            for old, new in zip(original.uvs, record().uvs, strict=True):
                self.assertAlmostEqual(new.x, (old.x + 1) / 4)
                self.assertAlmostEqual(new.y, (old.y + 2) / 3)
            padded = record()
            session.undo()
            self.assertEqual((record(), pixels()), (original, bytes([255]) * 4))
            session.redo()
            path = Path(directory).resolve() / 'padded.zipzi'
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            self.assertEqual((record(), len(pixels())), (padded, 48))

            add = v.CommandEditParameterKeyforms(targets=(mesh,), parameter=parameter, value=0,
                    action=v.ParameterKeyformAction.ADD_ENDPOINTS_AND_MIDPOINT)
            before = session.query(v.QuerySummary())
            with self.assertRaises(zipzi.SdkFailure) as err, session.draft() as draft:
                draft.apply(replace(add, targets=(mesh, str(uuid4()))))
            self.assertEqual(err.exception.code, 'INVALID_BINDING_TARGET')
            self.assertEqual(session.query(v.QuerySummary()), before)
            with session.draft() as draft:
                draft.apply(add)
            paths = v.InfluenceReport.from_wire(session.query(v.QueryParameterInfluences(
                parameter=parameter, offset=0, limit=1)).value)
            self.assertEqual(paths.paths[0].nodes[-1].id, mesh)
            self.assertEqual(paths.unique_targets, 1)
            history = session.info()['history']
            with session.draft() as draft:
                draft.apply(add)
            self.assertEqual(session.info()['history'], history)
            with session.draft() as draft:
                draft.apply(replace(add, action=v.ParameterKeyformAction.DELETE_CURRENT))
                draft.apply(replace(add, action=v.ParameterKeyformAction.DELETE_ALL))

    def test_bone_segment_and_physics_chain(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        part = case['setup'][0]['value']['id']
        create_segment = v.CommandCreateBoneSegment(part_id=v.PartId(value=part), spec=v.BoneSegmentSpec(
            id=str(uuid4()), name='Child', parent=v.SpaceParentIdBone(value=case['bone']), endpoints=((8, 1), (8, 4)),
            context=v.ReparentContext(parameter_values={}, parameter_domain=(), edit_time_seconds=0), meshes=()))
        group, node = str(uuid4()), str(uuid4())
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup']))
            with self.assertRaises(zipzi.SdkFailure) as err, session.draft() as draft:
                draft.apply(replace(create_segment, spec=replace(create_segment.spec, meshes=(case['mesh'],))))
            self.assertEqual(err.exception.code, 'BOUND_MESH')
            with session.draft() as draft:
                draft.apply(create_segment, v.CommandPhysics(edit=v.PhysicsEditCreateGroup(
                    asset_id=str(uuid4()), id=group, name='Chain')))
            record, = session.query(v.QueryObjects(addresses=(v.ObjectAddress(
                kind=v.ObjectKind.BONE, id=create_segment.spec.id),))).records(v.BoneRecord)
            self.assertAlmostEqual(record.bone.setup.rotation, 90)
            self.assertAlmostEqual(record.bone.length, 3)
            append = v.CommandPhysics(edit=v.PhysicsEditAppendNode(group_id=group, id=node))
            with session.draft() as draft:
                draft.apply(append)
            before = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.PHYSICS_NODE, id=node),)))
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(append)
            self.assertEqual(session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.PHYSICS_NODE, id=node),))), before)

    def test_posed_displacement_through_warp_and_glue(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        part = case['setup'][0]['value']['id']
        warp, left, right = (str(uuid4()) for _ in range(3))
        points = tuple(v.Vec2(x=x, y=y) for x,y in ((0.1,0.1),(0.8,0.1),(0.1,0.8)))
        geometry = v.MeshGeometry(vertex_ids=(42,7,99), positions=points, uvs=points,
                                  triangles=((42,7,99),))
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(v.Command.from_wire(case['setup'][0]),
                    v.CommandScene(edit=v.SceneEditCreate(id=warp, name='Warp', part_id=part,
                        object=v.SceneCreateWarp(bounds=(0,0,100,100)))),
                    v.CommandSceneContent(edit=v.SceneContentEditResizeWarp(transform_id=warp,
                        rows=1, columns=1, quad=False)),
                    v.CommandSceneContent(edit=v.SceneContentEditWarpPoints(transform_id=warp,
                        updates=(v.WarpPointPatch(row=1, column=1, point=v.Vec2(x=250,y=220)),))))
                for mesh in (left, right):
                    draft.apply(v.CommandCreateMeshUnder(under=v.ObjectAddress(kind=v.ObjectKind.PART,id=part),
                        spec=v.MeshCreateSpec(id=mesh, name='Triangle', geometry=geometry)))
                authored, = draft.query(v.QueryObjects(addresses=(v.ObjectAddress(
                    kind=v.ObjectKind.MESH, id=left),))).records(v.Mesh)
                draft.apply(v.CommandPutMesh(value=replace(authored, parent_id=v.SpaceParentIdWarp(value=warp))))
                created, = draft.apply(v.CommandBindMatchedGlueVertices(mesh_a=left, mesh_b=right,
                    vertices_a=(42,), vertices_b=(42,)))
                glue = created['created']
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.GLUE,id=glue),))
            pair = session.query(query).value['records'][0]['value']['pairs'][0]
            with session.draft() as draft:
                draft.apply(v.CommandPaintGlueWeights(glue=glue, mode=v.GlueBrushMode.RELEASE,
                    reverse=False, influences=((pair['id'], 0.2),)))
            updated = session.query(query).value['records'][0]['value']['pairs'][0]
            self.assertLess(updated['weight_a'], pair['weight_a'])
            def points_in_pose():
                with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},)))) as job:
                    job.wait()
                    with job.blob() as blob:
                        rows = json.loads(blob.read(0,blob.length))['frames'][0]['geometry']['drawables']
                return next(m['positions'] for m in rows if m['id'] == left)
            before = points_in_pose()
            with session.draft() as draft:
                draft.apply(v.CommandDisplaceMeshPose(targets=(v.MeshPoseDisplacement(mesh=left,
                    target=v.ShapeTargetBase(), updates=((42,v.Vec2(x=10,y=4)),)),), parameter_values={}))
            after = points_in_pose()
            self.assertAlmostEqual(after[0]['x']-before[0]['x'], 10, delta=0.003)
            self.assertAlmostEqual(after[0]['y']-before[0]['y'], 4, delta=0.003)
            self.assertEqual(after[1:], before[1:])
            with session.draft() as draft:
                draft.apply(v.CommandSceneContent(edit=v.SceneContentEditResizeWarp(transform_id=warp,
                    rows=2, columns=2, quad=False)))
                metrics = v.WarpGridPreviewMetrics.from_wire(draft.query(v.QueryWarpGridMetrics(
                    warp=warp, bezier=False)).value)
                self.assertGreater(metrics.samples_per_shape, 4)
                self.assertEqual(metrics.shapes, 1)

    def test_pose_displacement_skips_inactive_glue_endpoint(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        left = case['mesh']
        right, slot, placeholder = (str(uuid4()) for _ in range(3))
        geometry = v.Command.from_wire(case['setup'][5]).spec.geometry
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup'][:6]))
                draft.apply(v.CommandRig(edit=v.RigEditCreateSlot(id=slot, name='Switcher',
                    bone=case['setup'][1]['bone']['id'], placeholders=(v.Placeholder(id=placeholder, name='Switcher'),), setup_placeholder_id=placeholder)),
                    v.CommandCreateMeshUnder(under=v.ObjectAddress(kind=v.ObjectKind.SLOT, id=slot),
                        spec=v.MeshCreateSpec(id=right, name='Inactive endpoint', geometry=geometry)),
                    v.CommandBindMatchedGlueVertices(mesh_a=left, mesh_b=right,
                        vertices_a=(42,), vertices_b=(42,)),
                    v.CommandRig(edit=v.RigEditSetSlotPlaceholder(slot=slot, placeholder=None)))
            def sample():
                with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},)))) as job:
                    job.wait()
                    with job.blob() as blob:
                        drawables = json.loads(blob.read(0, blob.length))['frames'][0]['geometry']['drawables']
                self.assertFalse(next(d['enabled'] for d in drawables if d['id'] == right))
                return next(d['positions'] for d in drawables if d['id'] == left)
            before = sample()
            with session.draft() as draft:
                draft.apply(v.CommandDisplaceMeshPose(parameter_values={}, targets=(
                    v.MeshPoseDisplacement(mesh=left, target=v.ShapeTargetBase(),
                                           updates=((42, v.Vec2(x=1, y=0)),)),)))
            after = sample()
            self.assertEqual(after[0], dict(x=before[0]['x'] + 1, y=before[0]['y']))
            self.assertEqual(after[1:], before[1:])
            session.undo()
            self.assertEqual(sample(), before)

    def test_cross_bone_control_shape_dependencies(self):
        import json
        case = json.loads((ROOT / 'fixtures/sparse-weights.json').read_text())
        owner, driver = (c['bone']['id'] for c in case['setup'] if c['command'] == 'create_bone')
        slot, parameter, active, zero = (str(uuid4()) for _ in range(4))
        point = v.Vec2(x=1, y=2)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(*(v.Command.from_wire(c) for c in case['setup'][:3]))
                choice = v.Placeholder(id=str(uuid4()), name='Control slot')
                draft.apply(v.CommandRig(edit=v.RigEditCreateSlot(id=slot, bone=owner,
                    name='Control slot', placeholders=(choice,), setup_placeholder_id=choice.id)))
                for identity, weight in ((active, 1), (zero, 0)):
                    influences = tuple(v.MeshSkinInfluence(id=i, bind=v.BoneInfluence(
                        bone_id=bone, local=point, weight=w))
                        for i, (bone, w) in enumerate(((driver, weight), (owner, 1 - weight))))
                    shape = v.ControlShape(vertex_ids=(42,), vertices=(point,),
                        kind=v.ControlKindPoint(rotation=0), skinning=v.MeshSkinning(vertices=(
                            v.MeshSkinVertex(vertex_id=42, influences=influences),)))
                    draft.apply(v.CommandRig(edit=v.RigEditCreateControlShape(
                        id=identity, name='Point', slot=slot, shape=shape)))
                draft.apply(v.CommandCreateParameter(spec=v.ParameterCreateSpec(
                    id=parameter, name='Driver', minimum=0, maximum=1, default_value=0)),
                    v.CommandEditParameterKeyforms(targets=(driver,), parameter=parameter, value=0,
                        action=v.ParameterKeyformAction.ADD_ENDPOINTS))
            report = session.query(v.QueryBoneReparentDependencies(bone=driver)).value
            edges = {(e['source']['id'], e['relation']) for e in report['evidence'] if e['target']['id'] == driver}
            self.assertIn((active, 'skinning'), edges)
            self.assertIn((zero, 'reference'), edges)
            paths = session.query(v.QueryParameterInfluences(parameter=parameter, offset=0, limit=32)).value
            self.assertEqual({p['nodes'][-1]['id'] for p in paths['paths']}, {driver, active})

    def test_put_mesh_protects_sequence_table(self):
        fixture = ROOT / 'fixtures/spine_compat/dating/sequence.json'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(fixture, v.ImportFormat.SPINE) as job:
                job.wait()
            model = session.model
            track, = model.motions['seq'].tracks
            mesh = model.meshes.by_id(track.target_id).record()
            table = mesh.sequence
            for change in (None, replace(table, frames=table.frames[::-1]), replace(table, setup=1)):
                with (
                    self.assertRaisesRegex(zipzi.SdkFailure, 'READ_ONLY_SEQUENCE'),
                    session.draft() as draft,
                ):
                    draft.apply(v.CommandPutMesh(value=replace(mesh, sequence=change)))
                self.assertEqual(session.model.source, model.source)
            with session.draft() as draft:
                draft.apply(v.CommandPutMesh(value=replace(mesh, name='Renamed')))
            self.assertEqual(session.model.meshes['Renamed'].record().sequence, table)

    def test_skeletal_constraint_authoring_and_key_identity(self):
        fixture = ROOT / 'fixtures/spine_compat/dating/timed-tracks.json'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(fixture, v.ImportFormat.SPINE) as job:
                job.wait()

            def records(kind, record_type):
                return session.query(v.QueryCollection(kind=kind, offset=0, limit=16)).records(record_type)

            def channels():
                motion, = records(v.ObjectKind.MOTION, v.MotionClip)
                return motion.tracks

            source, = records(v.ObjectKind.SKELETAL_CONSTRAINT, v.RigConstraint)
            motion, = records(v.ObjectKind.MOTION, v.MotionClip)
            clone = replace(source, id=str(uuid4()), name='Second swing', skin_required=False)
            write = v.MotionCurveEditWriteConstraintKey(constraint=clone.id, channel=v.ConstraintChannel.DAMPING,
                track_id=str(uuid4()), key_id=str(uuid4()), time=0.1, value=0.25)
            reset = v.MotionCurveEditInsertPhysicsReset(constraint=clone.id, track_id=str(uuid4()),
                key_id=str(uuid4()), time=0.1)
            with session.draft('Create, reorder and key a constraint') as draft:
                draft.apply(v.CommandRig(edit=v.RigEditCreateConstraint(constraint=clone)),
                    v.CommandRig(edit=v.RigEditMoveConstraint(id=clone.id, index=0)),
                    v.CommandMotionCurve(clip=motion.id, edit=write),
                    v.CommandMotionCurve(clip=motion.id, edit=reset))
            self.assertEqual(records(v.ObjectKind.SKELETAL_CONSTRAINT, v.RigConstraint), (clone, source))
            with session.draft('Update the same frame') as draft:
                draft.apply(v.CommandMotionCurve(clip=motion.id, edit=replace(write,
                    track_id=str(uuid4()), key_id=str(uuid4()), value=0.75)),
                    v.CommandMotionCurve(clip=motion.id, edit=replace(reset,
                        track_id=str(uuid4()), key_id=str(uuid4()))))
            keyed = channels()
            track, = (t for t in keyed if isinstance(t.binding, v.TrackBindingProperty) and t.binding.key == v.PropertyKeyConstraint(constraint=clone.id, channel=write.channel))
            self.assertEqual((track.id, track.content.initial.id, track.content.initial.value),
                             (write.track_id, write.key_id, 0.75))
            resets, = (t for t in keyed if t.binding == v.TrackBindingPhysicsReset(constraint=clone.id))
            self.assertEqual((resets.id, [key.id for key in resets.content.keys]), (reset.track_id, [reset.key_id]))
            with session.draft('Remove the constraint and its keys') as draft:
                draft.apply(v.CommandRig(edit=v.RigEditRemoveConstraint(id=clone.id, remove_references=True)))
            self.assertEqual(channels(), motion.tracks)
            session.undo()
            self.assertEqual(channels(), keyed)

    def test_nested_functions_read_draft_edit_undo_and_reopen(self):
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/calls/blink-v53.zipzi') as job:
                job.wait(timeout=15)
            catalog = session.query(v.QueryFunctionCatalog(offset=0, limit=64)).value['records']
            names = {r['name']: r['definition'] for r in catalog}
            happy = names['Happy']
            detail = session.query(v.QueryFunctionDefinition(definition=happy)).value
            calls = {c['id']: c for c in detail['body']['calls']}
            self.assertEqual(calls['blink']['function_id'], names['Blink'])
            pace = calls[calls['blink']['arguments']['time']['call_id']]['function_id']
            query = v.QueryFunctionSamples(definition=happy, inputs={'time': 48 / 30}, outputs=())

            def lid(reader, q=query):
                rotation, = [a for a in reader.query(q).value.values()
                             if a['value'].get('unit') == 'degrees']
                self.assertEqual(rotation['path'][0], 'blink')
                return rotation['value']['value']

            self.assertAlmostEqual(lid(session), 18)
            key = v.FunctionEditArgumentKey(owner=happy, call='blink', port='time',
                axis='time', curve=pace, create=False, coordinate=48 / 30, value=5 / 30)
            with session.draft('Change one pace key') as draft:
                draft.apply(v.CommandFunction(edits=(key,)))
                self.assertAlmostEqual(lid(draft), 9)
            self.assertAlmostEqual(lid(session), 9)
            self.assertAlmostEqual(lid(session, replace(query, definition=names['Idle'],
                                                       inputs={'time': 20 / 30})), 18)
            session.undo()
            self.assertAlmostEqual(lid(session), 18)
            session.redo()
            before = session.version
            with self.assertRaises(zipzi.SdkFailure):
                with session.draft() as draft:
                    draft.apply(v.CommandFunction(edits=(key, replace(key, value=0))))
            self.assertEqual(session.version, before)
            path = Path(folder) / 'nested.zipzi'
            with session.save(path) as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            self.assertAlmostEqual(lid(session), 9)

    def test_bone_and_warp_columns_roundtrip_through_typed_commands(self):
        import json
        from zipzi.docs.recipes import read_all

        bone, warp, parameter, pose, lattice = (str(uuid4()) for _ in range(5))
        x = v.PropertyKeyBone(bone=bone, channel=v.BoneChannel.X)
        y = v.PropertyKeyBone(bone=bone, channel=v.BoneChannel.Y)
        points = v.PropertyKeyWarpPoints(deformer=warp)
        opacity = v.PropertyKeyWarpAppearance(deformer=warp, channel=v.MeshAppearanceChannel.OPACITY)

        def create(binding, *keys):
            axis = v.BindingAxis(id=str(uuid4()), parameter_id=parameter,
                samples=tuple(v.BindingSample(id=str(uuid4()), value=p) for p in (0., 1.)))
            return (v.CommandBindingGrid(edit=v.BindingGridEditCreateProperties(id=binding, properties=keys)),
                    v.CommandBindingGrid(edit=v.BindingGridEditEdit(owner=binding,
                        operation=v.GridOperationAddAxis(axis=axis))))

        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory:
            session = runtime.sessions.create()

            def group(binding):
                address = v.ObjectAddress(kind=v.ObjectKind.SCENE_BINDING, id=binding)
                return session.query(v.QueryObjects(addresses=(address,))).records(v.SceneBinding)[0]

            def readers(binding, output=None):
                return [a['id'] for a in session.query(v.QueryFunctionTableReaders(
                    binding=binding, output=output)).value]

            def edit(*edits):
                with session.draft('Edit property columns') as draft:
                    draft.apply(v.CommandFunction(edits=edits))

            with session.draft('Create ordinary samples') as draft:
                draft.apply(v.CommandCreateParameter(spec=v.ParameterCreateSpec(
                        id=parameter, name='Move', minimum=0., maximum=1., default_value=0.)),
                    v.CommandScene(edit=v.SceneEditCreate(id=warp, name='Warp',
                        object=v.SceneCreateWarp(bounds=(0., 0., 100., 100.)))),
                    v.CommandScene(edit=v.SceneEditCreate(id=bone, name='Pivot', parent_id=warp,
                        object=v.SceneCreateBone(origin=v.PreciseVec2(x=0.25, y=0.5)))),
                    *create(pose, x, y), *create(lattice, points, opacity))

            def address(binding):
                axis, = group(binding).axes
                return {axis.id: axis.samples[1].id}

            edit(v.FunctionEditSetShapeScalar(binding=pose, key=x, samples=address(pose), value=0.875),
                 v.FunctionEditSetShapeScalar(binding=lattice, key=opacity, samples=address(lattice), value=0.5))
            for binding, field in [(pose, 'x'), (lattice, 'opacity')]:
                before = group(binding)
                port = before.track.value.ports[field]
                application, = readers(binding, port)
                self.assertEqual(len(readers(binding)), 3)
                edit(v.FunctionEditIsolateColumn(application=application))
                self.assertNotIn(field, group(binding).track.value.ports)
                self.assertNotIn(application, readers(binding))
                query = (v.QueryFunctionSources(object=bone, channel=v.ChannelBone(value=v.BoneChannel.X))
                         if binding == pose else v.QueryFunctionSources(object=warp))
                writer, = (s for s in session.query(query).value if s['record'] == application)
                isolated = writer['binding']
                self.assertNotEqual(isolated, binding)
                self.assertEqual(readers(isolated, writer['port']), [application])
                self.assertEqual(group(isolated).track.value.outputs[writer['port']],
                                 before.track.value.outputs[port])
                self.assertNotEqual(address(binding), address(isolated))
                if binding == pose:
                    targets = v.OriginalShapeTargetOrdinary(
                        samples={key: tuple(address(key).values()) for key in (pose, isolated)})

                    def original(action):
                        with session.draft('Bone original') as draft:
                            draft.apply(v.CommandSceneContent(edit=v.SceneContentEditDeformerOriginal(
                                transform_id=bone, target=targets, action=action, context={parameter: 1.})))

                    original(v.DeformerOriginalActionUpdate())
                    saved = group(isolated).track.value
                    edit(v.FunctionEditSetShapeScalar(binding=isolated, key=x,
                                                      samples=address(isolated), value=0.4))
                    self.assertNotEqual(group(isolated).track.value, saved)
                    original(v.DeformerOriginalActionRestore(allow_resize=False))
                    self.assertEqual(group(isolated).track.value, saved)
                edit(v.FunctionEditRejoinColumn(application=application, binding=binding))
                after = group(binding).track.value
                self.assertEqual(before.track.value.outputs[port], after.outputs[after.ports[field]])
                self.assertEqual(readers(binding, after.ports[field]), [application])
                edit(v.FunctionEditDisconnectColumn(application=application))
                self.assertNotIn(field, group(binding).track.value.ports)
                session.undo()
                self.assertEqual(group(binding).track.value, after)
            destination = Path(directory) / 'columns.zipzi'
            with session.save(destination) as job:
                job.wait(timeout=15)
            with session.open(destination) as job:
                job.wait(timeout=15)
            request = v.SampleRequest(input=v.SampleInputParameters(values=({parameter: 1.},)),
                                      bones=v.BoneSelection(ids=(bone,)))
            with session.samples(request) as job:
                job.wait(timeout=15)
                with job.blob() as blob:
                    observed, = json.loads(read_all(blob))['frames'][0]['bones']
            self.assertEqual(observed['local_before_constraints']['x'], 0.875)
            self.assertEqual(observed['capabilities']['nearest_warp'], warp)
            self.assertFalse(observed['capabilities']['solver'])
            self.assertFalse(observed['capabilities']['skinning'])
            self.assertIn(warp, observed['capabilities']['restriction'])

    def test_function_sources_and_repeated_activation_trace(self):
        import json
        from zipzi.docs.recipes import read_all
        import shutil
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder) / 'hair.zipzi'
            shutil.copyfile(ROOT / 'fixtures/function/playback/hair-v53.zipzi', path)
            with session.open(path) as job:
                job.wait(timeout=15)
            mesh = '00000000-0000-4000-8000-000000000002'
            query = v.QueryFunctionSources(object=mesh)
            sources = session.query(query).value
            self.assertEqual([r['kind'] for r in sources],
                             ['shape'] * 10 + ['physics_output', 'physics_input', 'motion', 'expression'])
            self.assertCountEqual((s['property']['kind'] for s in sources[1:10]),
                                  ['mesh_appearance'] * 7 + ['mesh_geometry', 'mesh_order'])
            binding = sources[0]['record']
            readers = session.query(v.QueryFunctionTableReaders(binding=binding)).value
            self.assertCountEqual([a['id'] for a in readers], [s['record'] for s in sources[:10]])
            single, = session.query(v.QueryFunctionTableReaders(
                binding=binding, output='opacity')).value
            self.assertEqual(single['target']['key']['channel'], 'opacity')
            output, physics_input, motion_source, expression = sources[10:]
            motion, add = motion_source['owner'], expression['owner']
            catalog = session.query(v.QueryFunctionProperties(
                motion=motion, offset=0, limit=256)).value
            opacity = next(r for r in catalog['records'] if r['key'] == {
                'kind': 'mesh_appearance', 'mesh': mesh, 'channel': 'opacity'})
            self.assertEqual(opacity['contribution'], 'offset')
            self.assertEqual(opacity['unit'], 'ratio')
            self.assertEqual(opacity['neutral'], 0.)
            sample = v.SampleRequest(function_target=mesh, input=v.SampleInputAnimation(
                times=(1., 1.6, 1.), motions=((motion, 0.), (motion, 2.4)),
                expressions=((add, .2), (add, 1.5)), physics=True))
            with session.samples(sample) as job:
                job.wait(timeout=15)
                with job.blob() as blob:
                    frames = json.loads(read_all(blob))['frames']
            traces = [f['function_trace'] for f in frames]
            self.assertEqual(traces[0]['contributions'], traces[2]['contributions'])
            self.assertEqual(traces[0]['states'], traces[2]['states'])
            state, = traces[0]['states']
            self.assertEqual(state['steps'], 60)
            self.assertGreater(state['integrations'], 0)
            self.assertEqual(state['address']['path'], [output['owner']])
            self.assertEqual(state['address']['instance'], output['instance'])
            rows = [r for r in traces[1]['contributions'] if sources[r['source']] == expression]
            self.assertEqual([r['activation'] for r in rows], [0, 1])
            self.assertAlmostEqual(rows[0]['value'], .2)
            cursor_binding = v.CursorPreviewBinding(axis=v.CursorPreviewAxis.RIGHT_X,
                influence_percent=50., reversed=True)
            with session.draft('Configure test drag') as draft:
                draft.apply(v.CommandEditorState(value=v.EditorState(
                    cursor_preview_bindings={expression['target']: cursor_binding})))
                cursor, = [s for s in draft.query(query).value if s['kind'] == 'cursor']
                drag = v.QueryFunctionSamples(definition=cursor['instance'],
                    inputs={'axis': -.8}, outputs=('value',))
                self.assertAlmostEqual(draft.query(drag).value['value']['value']['value'], .4)
            self.assertAlmostEqual(session.query(drag).value['value']['value']['value'], .4)
            session.undo()
            with session.draft('Configure interactive breathing') as draft:
                draft.apply(v.CommandEditorState(value=v.EditorState(
                    breath_preview_parameters=(expression['target'],))))
                breath, = [s for s in draft.query(query).value if s['kind'] == 'breath']
                wave = v.QueryFunctionSamples(definition=breath['instance'],
                    inputs={'time': 0.}, outputs=('value',))
                self.assertAlmostEqual(draft.query(wave).value['value']['value']['value'], .25)
            self.assertAlmostEqual(session.query(wave).value['value']['value']['value'], .25)
            session.undo()
            member = v.ReferenceEntryModelTargetRef(id=str(uuid4()),
                target=v.ModelTargetRefResolved(object_id=expression['target']))
            group = v.ModelParameterGroup(id=str(uuid4()), name='EyeBlink', parameters=(member,))
            with session.draft('Bind a model effect') as draft:
                draft.apply(v.CommandModelSettings(value=v.Model3Settings(groups=(group,), extensions={})))
                mapping, = [s for s in draft.query(query).value if s['kind'] == 'motion_effect']
                self.assertEqual(mapping['record'], member.id)
                auto, = [s for s in draft.query(query).value if s['kind'] == 'auto_eye_blink']
                self.assertEqual(auto['record'], member.id)

                def check_blink(reader):
                    detail = reader.query(v.QueryFunctionDefinition(definition=auto['instance'])).value
                    self.assertEqual(detail['session_outputs'], ('value',))
                    for outputs in ((), detail['session_outputs']):
                        with self.assertRaises(zipzi.SdkFailure) as error:
                            reader.query(v.QueryFunctionSamples(definition=auto['instance'],
                                inputs={}, outputs=outputs))
                        self.assertEqual(error.exception.code, 'FUNCTION_SESSION_REQUIRED')
                    instance = reader.query(v.QueryFunctionInstance(instance=auto['instance'])).value
                    self.assertEqual(instance['binding']['phase'], 'auto_eye_blink')

                check_blink(draft)
                generator = draft.query(v.QueryFunctionDefinition(definition=auto['definition'])).value
                self.assertEqual(generator['body']['max_wait'], 7.)
                mix = v.QueryFunctionSamples(definition=mapping['instance'],
                    inputs={'base': .8, 'effect': .5}, outputs=('value',))
                self.assertAlmostEqual(draft.query(mix).value['value']['value']['value'], .4)
            check_blink(session)
            self.assertAlmostEqual(session.query(mix).value['value']['value']['value'], .4)
            session.undo()
            self.assertEqual(session.query(query).value, sources)
            roots = session.query(v.QueryFunctionCatalog(offset=0, limit=64)).value['records']
            pose = next(r['definition'] for r in roots if r['definition'].startswith('pose/'))
            detail = session.query(v.QueryFunctionDefinition(definition=pose)).value
            instance = session.query(v.QueryFunctionInstance(instance=pose)).value
            self.assertEqual(instance['binding']['phase'], 'pose')
            self.assertTrue(all(d['parameter'] is None for d in instance['drivers'].values()))
            group, = detail['body']['calls']
            query_group = v.QueryFunctionDefinition(definition=group['function_id'])

            def pose_order(reader):
                return tuple(e['id'] for e in reader.query(query_group).value['body']['entries'])

            first, second = pose_order(session)
            with session.draft('Reorder pose entries') as draft:
                draft.apply(v.CommandPose(edit=v.PoseEditMove(ids=(second,), before=first,
                    destination=v.PoseCollectionEntries(group_id=group['id']))))
                self.assertEqual(pose_order(draft), (second, first))
            self.assertEqual(pose_order(session), (second, first))
            session.undo()
            self.assertEqual(pose_order(session), (first, second))
            physics = session.query(v.QueryFunctionInstance(instance=output['instance'])).value
            signature = session.query(v.QueryFunctionDefinition(definition=physics['definition'])).value
            self.assertEqual(physics['binding']['phase'], 'physics')
            self.assertIn(output['record'], signature['session_outputs'])
            self.assertEqual(physics['drivers'][physics_input['record']]['source']['parameter_id'],
                             expression['target'])
            rig = v.QueryFunctionDefinition(definition=output['definition'])

            def mobility(reader):
                nodes = reader.query(rig).value['body']['nodes']
                return next(n['mobility'] for n in nodes if n['id'] == output['node'])

            original = mobility(session)
            changed = .25 if original != .25 else .5
            patch = v.PhysicsPatch(asset_id=physics['binding']['owner'], asset_changes=(),
                rig=v.PhysicsRigPatch(group_id=output['owner'], changes=(
                    v.PhysicsPropertyVertexMobility(id=output['node'], value=changed),)))
            with session.draft('Edit a particle by node ID') as draft:
                draft.apply(v.CommandPhysics(edit=v.PhysicsEditPatch(patch=patch)))
                self.assertAlmostEqual(mobility(draft), changed)
            self.assertAlmostEqual(mobility(session), changed)
            session.undo()
            self.assertEqual(mobility(session), original)
            source = expression
            root = source['instance']
            entry = source['record']
            self.assertNotEqual(root, add)
            detail = session.query(v.QueryFunctionDefinition(definition=root)).value
            self.assertEqual(detail['body']['calls'][0]['function_id'], source['definition'])
            instance = session.query(v.QueryFunctionInstance(instance=root)).value
            self.assertEqual(instance['applications'][0]['id'], entry)
            raw = v.QueryFunctionSamples(definition=root, inputs={}, outputs=(entry,))

            def contribution(reader):
                result = reader.query(raw).value[entry]
                self.assertEqual(result['path'], (entry,))
                return result['value']['value']

            fields = v.ExpressionEntryFields(target=v.ExpressionTargetResolved(
                parameter_id=source['target']), value=.2, blend=v.ExpressionBlend.ADD)
            with session.draft('Edit the expression contribution') as draft:
                self.assertEqual(draft.query(query).value, sources)
                draft.apply(v.CommandExpression(edit=v.ExpressionEditPatchEntry(
                    id=entry, expected=fields, fields=replace(fields, value=.4))))
                self.assertAlmostEqual(contribution(draft), .4)
            self.assertAlmostEqual(contribution(session), .4)
            session.undo()
            self.assertAlmostEqual(contribution(session), .2)
            session.redo()
            self.assertAlmostEqual(contribution(session), .4)

    def test_stage_shared_uses_and_activation_curve(self):
        import shutil

        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder) / 'strands.zipzi'
            shutil.copyfile(ROOT / 'fixtures/function/playback/strands-v53.zipzi', path)
            with session.open(path) as job:
                job.wait(timeout=15)
            root = v.QueryFunctionDefinition(definition='physics/00000000-0000-4000-8000-000000000e05')

            def calls(reader):
                return reader.query(root).value['body']['calls']

            def config(reader):
                return [reader.query(v.QueryFunctionDefinition(
                    definition=c['function_id'])).value['body']['nodes'][1]['mobility']
                    for c in calls(reader)]

            left, right = calls(session)
            self.assertEqual(left['function_id'], right['function_id'])
            self.assertNotEqual(left['arguments'], right['arguments'])
            node = session.query(v.QueryFunctionInstance(instance=root.definition)).value['applications'][2]['target']['mapping']['node_id']
            prop = v.PhysicsPropertyVertexMobility(id=node, value=.25)
            detach = v.FunctionEditIndependentPhysics(group=right['id'], changes=(prop,))
            share = v.FunctionEditSharePhysics(group=right['id'], source=left['id'])
            start = config(session)
            with self.assertRaises(zipzi.SdkFailure):
                with session.draft('Refuse competing edits') as draft:
                    draft.apply(v.CommandFunction(edits=(share, detach)))
            self.assertEqual(config(session), start)
            with session.draft('Fork right and tune') as draft:
                draft.apply(v.CommandFunction(edits=(detach,)))
                self.assertEqual(config(draft), [start[0], .25])
                self.assertEqual(config(session), start)
            session.undo()
            self.assertEqual(calls(session), (left, right))
            session.redo()
            self.assertEqual(config(session), [start[0], .25])
            with session.draft('Rejoin') as draft:
                draft.apply(v.CommandFunction(edits=(share,)))
            self.assertEqual(calls(session), (left, right))
            expr = 'expression/00000000-0000-4000-8000-000000000e06'
            entry = session.query(v.QueryFunctionDefinition(
                definition=expr)).value['body']['calls'][0]['id']
            sample = v.QueryFunctionSamples(definition=expr, inputs={'time': 1.}, outputs=(entry,))

            def value(reader):
                return reader.query(sample).value[entry]['value']['value']

            self.assertAlmostEqual(value(session), .4)
            segment = v.MotionSegment(end=v.MotionKey(id=str(uuid4()), time=2., value=.8),
                curve=v.MotionCurveLinear(), frame_step=v.MotionFrameStepOff())
            animated = v.FunctionEditExpressionCurve(entry=entry, fps=30., segments=(segment,))
            with session.draft('Replace activation curve') as draft:
                draft.apply(v.CommandFunction(edits=(animated, animated)))
                self.assertAlmostEqual(value(draft), .5)
            with session.save() as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            self.assertEqual(calls(session), (left, right))
            self.assertAlmostEqual(value(session), .5)
            with session.draft('Hold first value') as draft:
                draft.apply(v.CommandFunction(edits=(replace(animated, segments=()),)))
                fixed = v.QueryFunctionSamples(definition=expr, inputs={}, outputs=(entry,))
                self.assertAlmostEqual(draft.query(fixed).value[entry]['value']['value'], .2)
            session.undo()
            self.assertAlmostEqual(value(session), .5)

    def test_scalar_functions_upgrade_in_memory_and_keep_two_typed_outputs(self):
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/playback/joy-v53.zipzi') as job:
                job.wait(timeout=15)
            domain = v.ControlDomain(minimum=0., maximum=1., default_value=0.,
                                     decimal_places=3, repeat=False)
            create = v.FunctionEditCreateComposite(id='response', name='Response', inputs=(
                v.Input(id='x', name='Smile', domain=v.DomainControl(value=domain)),
                v.Input(id='k', name='Strength', domain=v.DomainWeight())))
            arg = v.FunctionArgument
            edits = [create]
            for port, unit, start, end in [('eye', v.Unit.RATIO, 1., v.FunctionValueConstant(
                    unit=v.Unit.RATIO, value=.6)), ('cheek', v.Unit.CONTROL, 0.,
                                                    v.FunctionValueInput(input='x'))]:
                edits.extend((
                    v.FunctionEditAddScalarOp(owner='response', id=port, function='mix-'+port,
                        operation=v.ScalarOpLerp(unit=unit), arguments=(
                            arg(port='a', value=v.FunctionValueConstant(unit=unit, value=start)),
                            arg(port='b', value=end),
                            arg(port='k', value=v.FunctionValueInput(input='k')))),
                    v.FunctionEditExportOutput(owner='response', id=port, call=port, output='value'),
                    v.FunctionEditRenameOutput(owner='response', id=port, name=port.title())))
            command = v.CommandFunction(edits=tuple(edits))
            path = Path(folder) / 'response.zipzi'
            sample = v.QueryFunctionSamples(definition='response', inputs={'x': .8, 'k': .5},
                                            outputs=())
            with session.draft('Two scalar outputs') as draft:
                draft.apply(command)
                result = draft.query(sample).value
                self.assertAlmostEqual(result['eye']['value']['value'], .8)
                self.assertAlmostEqual(result['cheek']['value']['value'], .4)
                detail = draft.query(v.QueryFunctionDefinition(definition='response')).value
                self.assertEqual(detail['output_names']['eye'], 'Eye')
                leaf = draft.query(v.QueryFunctionDefinition(definition='mix-eye')).value
                self.assertEqual(dict(leaf['scalar_inputs']), {'a': 'ratio', 'b': 'ratio', 'k': 'weight'})
                self.assertEqual(dict(leaf['scalar_outputs']), {'value': 'ratio'})
                page = v.QueryFunctionConnections(address=v.PropertyAddressArgument(
                    owner='response', call='eye', port='a'),
                                                  offset=0, limit=2)
                options = draft.query(page).value
                self.assertEqual(options['unit'], 'ratio')
                self.assertEqual(options['next_offset'], 2)
                self.assertEqual(options['records'][0]['suggested_mapping']['op'], 'remap')
                last = draft.query(replace(page, offset=2)).value
                self.assertIsNone(last['next_offset'])
                self.assertEqual(last['records'][0]['error']['code'], 'FUNCTION_OUTPUT_CYCLE')
            session.undo()
            with self.assertRaises(zipzi.SdkFailure):
                session.query(sample)
            session.redo()
            with session.save(path) as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            self.assertEqual(session.query(sample).value, result)

            extract = v.FunctionEditExtractPure(owner='response', definition='shared',
                                                scope=v.ExtractionScope.SELECTED,
                                                name='Shared', call='nested', calls=('eye', 'cheek'))
            with session.draft('Extract both branches') as draft:
                draft.apply(v.CommandFunction(edits=(extract,)))
                nested = draft.query(sample).value
                for port in ('eye', 'cheek'):
                    self.assertEqual(tuple(nested[port]['path']), ('nested', port))
                    self.assertEqual(nested[port]['value'], result[port]['value'])
            session.undo()
            self.assertEqual(session.query(sample).value, result)
            session.redo()
            with session.save() as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            self.assertEqual(session.query(sample).value, nested)

    def test_grid_commands_and_queries_keep_their_public_fields(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/scalar/grid-v53.zipzi') as job:
                job.wait(timeout=15)
            mesh = session.query(v.QueryFunctionDefinition(
                definition='mesh/1d234209-b6fe-4dfe-b2d2-a3b798f93be5')).value['body']
            self.assertEqual(set(mesh), {'kind', 'sampling', 'axes', 'outputs'})
            self.assertEqual(mesh['sampling'], 'ordinary')
            positions = mesh['outputs']['positions']
            self.assertEqual(len(positions['values'][0]), len(positions['vertex_ids']))
            self.assertEqual(len(positions['values']), len(mesh['outputs']['opacity']['values']))
            axis, sample = str(uuid4()), str(uuid4())
            grid = v.ScalarGrid(unit=v.Unit.WEIGHT, axes=(v.GridAxis(
                id=axis, samples=(v.BindingSample(id=sample, value=0.),)),),
                cells=(v.ScalarCell(samples=(sample,), value=.25),))
            add = v.FunctionEditAddScalarGrid(
                owner='character', id='probe', function='constant-weight', grid=grid,
                arguments=(v.FunctionArgument(port=axis, value=v.FunctionValueConstant(
                    unit=v.Unit.CONTROL, value=0.)),))
            with session.draft('Create a scalar grid') as draft:
                draft.apply(v.CommandFunction(edits=(add,)))
                body = draft.query(v.QueryFunctionDefinition(definition='constant-weight')).value['body']
                self.assertEqual(set(body), {'kind', 'sampling', 'axes', 'outputs'})
                self.assertEqual(body['sampling'], 'exact')
                self.assertEqual(body['axes'][0]['samples'][0]['id'], sample)
                self.assertEqual(body['outputs']['value']['values'], (.25,))

    def test_scalar_grid_expands_a_slice_and_reopens_by_sample_identity(self):
        def gid(n):
            return f'58000000-0000-4000-8000-{n:012}'

        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/scalar/grid-v53.zipzi') as job:
                job.wait(timeout=15)
            table = v.QueryFunctionDefinition(definition='eye-weight')
            before = session.query(table).value['body']
            self.assertEqual(len(before['outputs']['value']['values']), 4)
            edits = [v.FunctionEditInsertScalarSample(function='eye-weight', axis=gid(n+1),
                     sample=v.BindingSample(id=gid(n+4), value=0.)) for n in (10, 20)]
            with session.draft('Add center samples') as draft:
                draft.apply(v.CommandFunction(edits=tuple(edits)))
                cells = draft.query(table).value['body']['outputs']['value']['values']
                self.assertEqual(len(cells), 9)
                self.assertAlmostEqual(cells[4], .4)
                draft.apply(v.CommandFunction(edits=(v.FunctionEditReorderScalarAxes(
                    function='eye-weight', axis_ids=(gid(21), gid(11))),)))
                body = draft.query(table).value['body']
                self.assertEqual(set(body), {'kind', 'axes', 'sampling', 'outputs'})
                self.assertEqual([a['id'] for a in body['axes']], [gid(21), gid(11)])
                self.assertEqual(body['axes'][0]['samples'][0]['id'], gid(22))
                self.assertEqual(body['axes'][1]['samples'][2]['id'], gid(13))
                self.assertAlmostEqual(body['outputs']['value']['values'][6], .2)
                draft.apply(v.CommandFunction(edits=(v.FunctionEditSetScalarCell(
                    function='eye-weight', output='value', samples={gid(11): gid(14), gid(21): gid(24)},
                    value=.75),)))
            session.undo()
            self.assertEqual(session.query(table).value['body'], before)
            session.redo()
            path = Path(folder) / 'expanded.zipzi'
            with session.save(path) as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            self.assertEqual(session.query(table).value['body']['outputs']['value']['values'][4], .75)
            with session.draft('Move and delete a slice') as draft:
                draft.apply(v.CommandFunction(edits=(v.FunctionEditMoveScalarSample(
                    function='eye-weight', sample_id=gid(14), value=10.),)))
                body = draft.query(table).value['body']
                self.assertEqual(body['axes'][1]['samples'][1]['value'], 10.)
                self.assertEqual(body['outputs']['value']['values'][4], .75)
                draft.apply(v.CommandFunction(edits=(v.FunctionEditDeleteScalarSample(
                    function='eye-weight', sample_id=gid(14)),)))
            cells = session.query(table).value['body']['outputs']['value']['values']
            self.assertEqual(len(cells), 6)
            self.assertTrue(all(s['id'] != gid(14) for a in session.query(table).value['body']['axes'] for s in a['samples']))

    def test_stage_upgrade_copy_preserves_original_and_history(self):
        import shutil

        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder) / "hair.zipzi"
            output = Path(folder) / "upgraded.zipzi"
            shutil.copyfile(ROOT / "fixtures/function/playback/hair-v53.zipzi", path)
            original = path.read_bytes()
            with session.open(path) as job:
                job.wait(timeout=15)
            expr = 'expression/00000000-0000-4000-8000-000000000e06'
            entry = session.query(v.QueryFunctionDefinition(
                definition=expr)).value['body']['calls'][0]['id']
            segment = v.MotionSegment(end=v.MotionKey(id=str(uuid4()), time=2., value=.8),
                curve=v.MotionCurveLinear(), frame_step=v.MotionFrameStepOff())
            curve = v.FunctionEditExpressionCurve(entry=entry, fps=30., segments=(segment,))
            sample = v.QueryFunctionSamples(definition=expr, inputs={'time': 1.}, outputs=(entry,))
            with session.draft('Animate before saving a copy') as draft:
                draft.apply(v.CommandFunction(edits=(curve,)))
            version = session.version
            with self.assertRaises(zipzi.SdkFailure):
                with session.save_upgrade_copy(path) as job:
                    job.wait(timeout=15)
            with session.save_upgrade_copy(output) as job:
                job.wait(timeout=15)
            self.assertEqual(session.version, version)
            self.assertEqual(path.read_bytes(), original)
            session.undo()
            fixed = replace(sample, inputs={})
            self.assertAlmostEqual(session.query(fixed).value[entry]['value']['value'], .2)
            session.redo()
            self.assertAlmostEqual(session.query(sample).value[entry]['value']['value'], .5)
            with session.open(output) as job:
                job.wait(timeout=15)
            self.assertAlmostEqual(session.query(sample).value[entry]['value']['value'], .5)
            with session.save() as job:
                job.wait(timeout=15)
            import json
            from zipfile import ZipFile
            with ZipFile(output) as archive:
                self.assertEqual(json.loads(archive.read("project.json"))["format_version"], 54)
            self.assertEqual(path.read_bytes(), original)

    def test_slider_step_source_and_consumption(self):
        import json
        import shutil
        from zipzi.docs.recipes import read_all
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder) / 'slider.zipzi'
            shutil.copyfile(ROOT / 'fixtures/function/playback/slider-v53.zipzi', path)
            with session.open(path) as job:
                job.wait(timeout=15)
            roots = session.query(v.QueryFunctionCatalog(offset=0, limit=64)).value['records']
            sliders = [r['definition'] for r in roots if r['definition'].startswith('slider/')]
            self.assertEqual(len(sliders), 2)
            details = [session.query(v.QueryFunctionInstance(instance=s)).value for s in sliders]
            last, = [d for d in details if len(d['applications']) == 1]
            self.assertEqual(last['binding']['phase'], 'slider')
            target = last['applications'][0]['target']['key']['bone']
            sample = v.SampleRequest(function_target=target, input=v.SampleInputAnimation(
                times=(0., .1, 0.), motions=(), expressions=(), physics=True))
            with session.samples(sample) as job:
                job.wait(timeout=15)
                with job.blob() as blob:
                    frames = json.loads(read_all(blob))['frames']
            for frame in frames:
                trace = frame['function_trace']
                first, second = trace['rig']['sliders']
                self.assertEqual(second['input'], .5)
                self.assertEqual(second['instance'], last['binding']['instance_id'])
                self.assertEqual(trace['contributions'][-1]['after'], 15.)

    def test_function_insertion_has_no_implicit_exports_or_presets(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/properties/soften-v53.zipzi') as job:
                job.wait(timeout=15)
            child = session.query(v.QueryFunctionDefinition(definition='Soften')).value
            self.assertEqual(tuple(child['presets']), ())
            self.assertEqual(dict(child['scalar_outputs']), {'result': 'ratio'})
            args = tuple(v.FunctionArgument(port=k, value=v.FunctionValueConstant(
                unit=unit, value=x)) for k, unit, x in (
                    ('gain', v.Unit.RATIO, 1.4), ('strength', v.Unit.WEIGHT, .5)))
            with session.draft('Insert, then export') as draft:
                draft.apply(v.CommandFunction(edits=(
                    v.FunctionEditCreateComposite(id='caller', name='Caller', inputs=()),
                    v.FunctionEditAddCall(owner='caller', id='use', function='Soften',
                                          arguments=args))))
                query = v.QueryFunctionDefinition(definition='caller')
                self.assertEqual(tuple(draft.query(query).value['scalar_outputs']), ())
                draft.apply(v.CommandFunction(edits=(v.FunctionEditExportOutput(
                    owner='caller', call='use', output='result', id='ratio'),)))
                sample = v.QueryFunctionSamples(definition='caller', inputs={}, outputs=())
                self.assertAlmostEqual(draft.query(sample).value['ratio']['value']['value'], 1.2)
            session.undo()
            with self.assertRaises(zipzi.SdkFailure):
                session.query(query)

    def test_function_ordered_call_reads_pose_at_the_solver_position(self):
        import json
        from zipzi.docs.recipes import read_all
        with self.factory() as runtime:
            self.assertIn('function_solver', runtime.capabilities())
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/properties/look-at-v53.zipzi') as job:
                job.wait(timeout=15)
            key = lambda i: f'61000000-0000-4000-8000-{i:012}'
            query = v.QueryCollection(kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=8)
            ik, call, _ = session.query(query).records(v.RigConstraint)
            self.assertEqual(call.kind.inputs['angle'], v.SolverSourceLocalRotation(bone=key(2)))
            self.assertEqual(call.kind.outputs[0], v.RotationOutput(port='eye', weight=1.))
            self.assertEqual(call.target, 'LookAt')
            sample = v.SampleRequest(function_target=key(4), input=v.SampleInputAnimation(
                times=(0.,), motions=(), expressions=(), physics=False))

            def check(position, angle, eye):
                with session.samples(sample) as job:
                    job.wait(timeout=15)
                    with job.blob() as blob:
                        frame, = json.loads(read_all(blob))['frames']
                step, = frame['function_trace']['rig']['function_steps']
                self.assertEqual(step['position'], position)
                self.assertAlmostEqual(step['inputs']['angle'], angle, places=5)
                self.assertAlmostEqual(step['outputs'][0]['after'], eye, places=5)

            check(1, 15., 10.)
            with session.draft('Read before IK') as draft:
                draft.apply(v.CommandRig(edit=v.RigEditMoveConstraint(id=call.id, index=0)))
                self.assertEqual(draft.query(query).records(v.RigConstraint)[1], ik)
            check(0, 0., 2.5)
            session.undo()
            check(1, 15., 10.)

    def test_function_expressions_share_a_definition_and_keep_local_entries(self):
        with self.factory() as runtime:
            self.assertIn('function_expressions', runtime.capabilities())
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/properties/happy-v53.zipzi') as job:
                job.wait(timeout=15)
            uses = v.QueryFunctionLocations(definition='SmileResponse', offset=0, limit=8)
            occurrences = session.query(uses).value['records']
            self.assertEqual(len(occurrences), 2)
            self.assertEqual({row['path'] for row in occurrences}, {('face',)})
            key = lambda i: f'60000000-0000-4000-8000-{i:012}'
            owner = 'expression/' + key(10)
            detail = session.query(v.QueryFunctionDefinition(definition=owner)).value
            parameter = next(port for port in detail['value_inputs'][key(11)]
                             if port.startswith('before/'))
            query = v.QueryFunctionSamples(definition=owner, outputs=(),
                                           inputs={'elapsed': .5, parameter: .8})
            def values(reader):
                raw = reader.query(query).value
                return [round(raw[key(i)]['value']['value'], 6) for i in (11, 12)]
            self.assertEqual(values(session), [.8, .4])
            with session.draft('Disconnect just one row') as draft:
                draft.apply(v.CommandFunction(edits=(v.FunctionEditDisconnectExpression(
                    entry=key(11)),)))
                self.assertEqual(values(draft), [1., .4])
            session.undo()
            self.assertEqual(values(session), [.8, .4])

    def test_function_periodic_and_independent_bone_weights(self):
        with self.factory() as runtime:
            self.assertIn('function_bone_channels', runtime.capabilities())
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/properties/turn-v53.zipzi') as job:
                job.wait(timeout=15)
            weight = v.PropertyAddressApplicationWeight(application='turn-link')
            query = v.QueryFunctionConnections(address=weight, offset=0, limit=8)
            self.assertEqual(session.query(query).value['read_at'], 'bone_base')
            preset = v.BreathDef(period=4., center=.5, amplitude=.25, phase=0.)
            edits = (
                v.FunctionEditSetProperty(address=weight, source=v.FunctionValueOutput(
                    call='head', output='weight')),
                v.FunctionEditCreateComposite(id='wave', name='Wave', inputs=(
                    v.Input(id='t', name='Time', domain=v.DomainValue(unit=v.Unit.SECONDS)),)),
                v.FunctionEditAddScalarOp(owner='wave', id='read', function='oscillator',
                    operation=v.ScalarOpPeriodic(preset=preset), arguments=(
                        v.FunctionArgument(port='time', value=v.FunctionValueInput(input='t')),)),
                v.FunctionEditExportOutput(owner='wave', id='wave', call='read', output='value'))
            with session.draft('Weight and periodic') as draft:
                draft.apply(v.CommandFunction(edits=edits))
                self.assertEqual(draft.query(query).value['current']['output'], 'weight')
                for t, expected in enumerate((.5, .75, .5, .25, .5)):
                    result = draft.query(v.QueryFunctionSamples(
                        definition='wave', inputs={'t': float(t)}, outputs=())).value
                    self.assertAlmostEqual(result['wave']['value']['value'], expected, places=6)
            session.undo()
            self.assertEqual(session.query(query).value['current']['value'], .5)

    def test_function_value_ports_are_independent_and_persist(self):
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            self.assertIn('function_values', runtime.capabilities())
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/playback/joy-v53.zipzi') as job:
                job.wait(timeout=15)
            units = {'amount': v.Unit.RATIO, 'delta': v.Unit.DISTANCE, 'time': v.Unit.SECONDS}
            inputs = tuple(v.Input(id=k, name=k, domain=v.DomainValue(unit=u))
                           for k, u in units.items())
            edits = [v.FunctionEditCreateComposite(id='raw', name='Values', inputs=inputs)]
            for key, unit in units.items():
                edits.extend((
                    v.FunctionEditAddScalarOp(owner='raw', id=key, function='read-' + key,
                        operation=v.ScalarOpMin(unit=unit), arguments=tuple(
                            v.FunctionArgument(port=p, value=v.FunctionValueInput(input=key))
                            for p in ('a', 'b'))),
                    v.FunctionEditExportOutput(owner='raw', id=key, call=key, output='value')))
            values = {'amount': 1.4, 'delta': -10., 'time': 25.}
            query = v.QueryFunctionSamples(definition='raw', inputs=values, outputs=())

            def check(reader):
                detail = reader.query(v.QueryFunctionDefinition(definition='raw')).value
                self.assertEqual(set(detail['value_inputs']), set(values))
                result = reader.query(query).value
                for name, value in values.items():
                    self.assertEqual(tuple(detail['value_inputs'][name]), (name,))
                    self.assertAlmostEqual(result[name]['value']['value'], value)

            with session.draft('Pass values unchanged') as draft:
                draft.apply(v.CommandFunction(edits=tuple(edits)))
                check(draft)
            session.undo()
            with self.assertRaises(zipzi.SdkFailure):
                session.query(query)
            session.redo()
            path = Path(folder) / 'values.zipzi'
            with session.save(path) as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            check(session)
            with self.assertRaises(zipzi.SdkFailure):
                session.query(replace(query, inputs=dict(values, time=-1.)))

    def test_function_paged_occurrences_and_scoped_readers(self):
        with self.factory() as runtime:
            self.assertIn('function_inspection', runtime.capabilities())
            self.assertIn('function_properties', runtime.capabilities())
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/scalar/smile-v53.zipzi') as job:
                job.wait(timeout=15)
            def read(query):
                return session.query(query).value
            uses = v.QueryFunctionLocations(definition='SmileResponse', offset=0, limit=1)
            self.assertFalse(read(v.QueryFunctionInstances(
                definition='SmileResponse', offset=0, limit=1))['records'])
            occurrence, = read(uses)['records']
            self.assertEqual(occurrence['path'], ('use-SmileResponse',))
            nested = v.FunctionCallAddressPath(instance=occurrence['instance'],
                path=occurrence['path'] + ('narrow',))
            query = v.QueryFunctionCall(address=nested, offset=0, limit=1)
            detail = read(query)
            self.assertEqual([s['owner'] for s in detail['scopes']], ['character', 'SmileResponse'])
            self.assertEqual(detail['records'][0]['port'], 'b')
            self.assertEqual(detail['records'][0]['call'], 'eyeRatio')
            local = v.FunctionCallAddressLocal(owner='SmileResponse', call='narrow')
            self.assertEqual(read(replace(query, address=local))['call'], detail['call'])
            root = replace(query, address=replace(nested, path=occurrence['path']))
            self.assertEqual(read(root)['next_offset'], 1)
            self.assertIsNone(read(replace(root,offset=1))['next_offset'])
            self.assertEqual({read(replace(root,offset=i))['records'][0]['kind'] for i in (0,1)},
                             {'application'})
            for q in (replace(query, address=replace(nested, path=())),
                      replace(query, address=replace(nested, path=('narrow',))),
                      replace(uses, limit=0), replace(query, limit=257)):
                with self.assertRaises(zipzi.SdkFailure):
                    read(q)

    def test_function_instance_identity_channel_reads_and_draft_cancel(self):
        import json
        import shutil
        from zipzi.docs.recipes import read_all
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder) / 'slider.zipzi'
            shutil.copyfile(ROOT / 'fixtures/function/scalar/slider-v53.zipzi', path)
            with session.open(path) as job:
                job.wait(timeout=15)
            roots = session.query(v.QueryFunctionCatalog(offset=0, limit=64)).value['records']
            motions = [r for r in roots if r['definition'].startswith('motion/')]
            self.assertEqual(len(motions), 2)
            for row in motions:
                self.assertEqual(row['instance_count'], 1)
                self.assertTrue(row['reusable'])
                name = row['definition']
                detail = session.query(v.QueryFunctionDefinition(definition=name)).value
                self.assertTrue({'drivers', 'applications', 'binding', 'locations'}.isdisjoint(detail))
                page = session.query(v.QueryFunctionInstances(definition=name, offset=0, limit=1)).value
                root, = page['records']
                self.assertIsNone(page['next_offset'])
                self.assertNotEqual(root['instance'], name)
                self.assertEqual(root['definition'], name)
                self.assertEqual(root['drivers']['time']['kind'], 'clock')
                self.assertEqual(session.query(v.QueryFunctionInstance(instance=root['instance'])).value, root)
                with self.assertRaises(zipzi.SdkFailure) as error:
                    session.query(v.QueryFunctionInstance(instance=name))
                self.assertEqual(error.exception.code, 'MISSING_FUNCTION_INSTANCE')
            slider = next(r['definition'].split('/')[1] for r in roots
                          if r['definition'].startswith('slider/'))
            def source(channel):
                return v.QueryFunctionSources(object=slider, channel=v.ChannelConstraint(value=channel))
            query = source(v.ConstraintChannel.TIME)
            existing, = session.query(query).value
            self.assertEqual(existing['kind'], 'constraint_input')
            self.assertTrue(existing['inputs'])
            self.assertFalse(session.query(source(v.ConstraintChannel.MIX)).value)
            def edit(channel, unit, value):
                address = v.PropertyAddressState(key=v.PropertyKeyConstraint(constraint=slider, channel=channel))
                source = v.FunctionValueConstant(unit=unit, value=value)
                return v.FunctionEditSetProperty(address=address, source=source)
            time = edit(v.ConstraintChannel.TIME, v.Unit.SECONDS, .4)
            command = v.CommandFunction(edits=(time, edit(v.ConstraintChannel.MIX, v.Unit.WEIGHT, .5)))
            props = v.QueryFunctionConnections(address=time.address, offset=0, limit=8)
            initial = session.query(props).value
            self.assertEqual(initial['unit'], 'seconds')
            self.assertEqual(initial['disconnect'], 'setup')
            self.assertEqual(initial['current']['kind'], 'output')
            preflight = v.QueryFunctionSourcePlan(address=time.address, source=time.source)
            steps = session.query(preflight).value
            self.assertEqual([e['kind'] for e in steps], ['add_scalar_op', 'set_constraint_input'])
            self.assertEqual(steps[0]['operation']['op'], 'constant')
            with self.assertRaises(zipzi.SdkFailure):
                session.query(replace(preflight, source=v.FunctionValueConstant(
                    unit=v.Unit.DEGREES, value=.4)))
            with session.draft('Preview two channels') as draft:
                draft.apply(command)
                candidate, = draft.query(query).value
                self.assertFalse(candidate['inputs'])
                self.assertEqual(candidate['path'], (draft.query(props).value['current']['call'],))
                mix, = draft.query(source(v.ConstraintChannel.MIX)).value
                self.assertNotEqual(mix['path'], candidate['path'])
                draft.cancel()
            self.assertEqual(session.query(query).value, (existing,))
            with session.draft('Set two channels') as draft:
                draft.apply(command)
            sample = v.SampleRequest(function_target=slider, input=v.SampleInputAnimation(
                times=(0., .1, 0.), motions=(), expressions=(), physics=True))
            with session.samples(sample) as job:
                job.wait(timeout=15)
                with job.blob() as blob:
                    frames = json.loads(read_all(blob))['frames']
            for frame in frames:
                trace = frame['function_trace']
                step, = trace['rig']['sliders']
                self.assertAlmostEqual(step['input'], .4)
                self.assertAlmostEqual(step['sample_time'], .4)
                self.assertAlmostEqual(step['mix'], .5)
                for i, row in enumerate(trace['sources']):
                    if row['kind'] == 'constraint_input':
                        self.assertEqual(trace['participation'][i], 'applied')
                        item, = [c for c in trace['contributions'] if c['source'] == i]
                        self.assertAlmostEqual(item['value'], .4 if row['channel']['Constraint'] == 'time' else .5)
            session.undo()
            self.assertEqual(session.query(query).value, (existing,))

    def test_character_contributions_and_pure_call_samples_are_distinct(self):
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.open(ROOT / 'fixtures/function/controls/joy-v53.zipzi') as job:
                job.wait(timeout=15)
            root = session.query(v.QueryFunctionDefinition(definition='character')).value['body']
            ids = {p['name']: p['id'] for p in root['inputs']}
            joy, smile, eye = (ids[k] for k in ('Joy', 'Smile', 'EyeOpen'))
            inputs = {joy: 1., smile: 0., eye: 1.}
            outputs = ('apply-NarrowEyes',)
            query = v.QueryFunctionControls(inputs=inputs, outputs=outputs)
            weights = v.QueryFunctionConnections(address=v.PropertyAddressApplicationWeight(
                application=outputs[0]), offset=0, limit=32)

            def check(reader, delta):
                options = reader.query(weights).value
                self.assertEqual(options['unit'], 'weight')
                sources = {row['value']['input']: row for row in options['records']
                           if row['value']['kind'] == 'input'}
                self.assertEqual(sources[eye]['error']['code'], 'CONTROL_CYCLE')
                self.assertEqual(sources[joy]['suggested_mapping']['op'], 'remap')
                result = reader.query(query).value
                controls_only = reader.query(replace(query, outputs=())).value
                self.assertFalse(controls_only['outputs'])
                self.assertEqual(controls_only['contributions'], result['contributions'])
                self.assertEqual(result['entry'], inputs)
                self.assertAlmostEqual(result['parameters'][smile], delta)
                self.assertAlmostEqual(result['parameters'][eye], 1 - delta / 2)
                self.assertEqual([c['parameter'] for c in result['contributions']], [smile, eye])
                self.assertAlmostEqual(result['outputs'][outputs[0]]['arguments']['x'], delta)

            check(session, .8)
            raw = session.query(v.QueryFunctionSamples(definition='character',
                                inputs=inputs, outputs=outputs)).value
            self.assertEqual(raw[outputs[0]]['arguments']['x'], 0.)
            edit = v.FunctionEditScalarKey(owner='HappyFace', call='delta',
                axis='x', coordinate=1., value=.4, unit=v.Unit.CONTROL)
            with session.draft('Edit shared smile curve') as draft:
                draft.apply(v.CommandFunction(edits=(edit,)))
                check(draft, .4)
            check(session, .4)
            session.undo()
            check(session, .8)
            session.redo()
            path = Path(folder) / 'joy.zipzi'
            with session.save(path) as job:
                job.wait(timeout=15)
            with session.open(path) as job:
                job.wait(timeout=15)
            check(session, .4)

    def test_motion_pages_and_local_slot_edits(self):
        fixture = ROOT / 'fixtures/spine_compat/dating/timed-tracks.json'
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            with session.import_project(fixture, v.ImportFormat.SPINE) as job:
                job.wait()
            summary_query = v.QueryMotionSummaries(offset=0, limit=1)
            summary, = session.query(summary_query).records(v.MotionSummary)
            self.assertEqual(summary.name, 'shift')
            clip = summary.id
            tracks_query = v.QueryMotionTracks(clip=clip, offset=0, limit=256)
            before = session.query(tracks_query)
            tracks = before.records(v.MotionTrackSummary)
            self.assertEqual(len(tracks), summary.track_count)
            self.assertIn(v.MotionTrackKind.PHYSICS_RESET, {t.kind for t in tracks})
            self.assertEqual(session.query(replace(summary_query, clip=clip)).records(v.MotionSummary), (summary,))
            slots = session.query(v.QueryCollection(kind=v.ObjectKind.SLOT, offset=0, limit=16)).records(v.Slot)
            slot = next(s for s in slots if s.setup_placeholder_id)
            keys = [str(uuid4()) for _ in range(3)]

            def write(time, placeholder, key_id=None):
                return v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteSlotAttachment(
                    slot=slot.id, time=time, key_id=key_id, placeholder_id=placeholder))

            def delete(track_id, key_id):
                return v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditDeleteKeys(value=(
                    v.MotionKeyRef(track_id=track_id, key_id=key_id),)))

            with session.draft() as draft:
                draft.apply(write(1, None, keys[2]), write(0, slot.setup_placeholder_id, keys[0]),
                            write(0.5, None, keys[1]))
                track, = draft.query(replace(tracks_query, kind=v.MotionTrackKind.ATTACHMENT)).records(v.MotionTrackSummary)
                self.assertEqual((track.clip, track.target_id, track.key_count), (clip, slot.id, 3))
                data_query = v.QueryMotionTrackData(clip=clip, tracks=(track.id,), offset=0, limit=2)
                page = draft.query(data_query)
                part, = page.records(v.TrackData)
                self.assertEqual([k.id for k in part.content.keys], keys[:2])
                self.assertIsNone(part.content.keys[1].placeholder_id)
                self.assertEqual(page.value["next_offset"], 2)
                tail = draft.query(replace(data_query, offset=2))
                last, = tail.records(v.TrackData)
                self.assertEqual([k.id for k in last.content.keys], keys[2:])
                self.assertIsNone(tail.value["next_offset"])
            for invalid, code in [
                (replace(data_query, tracks=(track.id, track.id)), "DUPLICATE_ID"),
                (replace(data_query, tracks=(track.id, str(uuid4()))), "MISSING_MOTION_TRACK"),
                (replace(data_query, limit=0), "RESOURCE_LIMIT"),
                (replace(data_query, limit=257), "RESOURCE_LIMIT"),
            ]:
                with self.assertRaises(zipzi.SdkFailure) as failure:
                    session.query(invalid)
                self.assertEqual(failure.exception.code, code)
            with self.assertRaises(zipzi.SdkFailure) as stale:
                session.query(tracks_query, source=before.source)
            self.assertEqual(stale.exception.code, 'STALE_SOURCE')

            # One time, both bounds inclusive. Changing the selection retains its ID.
            key_query = v.QueryMotionKeys(clip=clip, track=track.id, start=0.5, end=0.5, offset=0, limit=1)
            hidden, = session.query(key_query).records(v.AttachmentKey)
            self.assertEqual((hidden.id, hidden.placeholder_id), (keys[1], None))
            with session.draft() as draft:
                draft.apply(write(0.5, slot.setup_placeholder_id, str(uuid4())))
            shown, = session.query(key_query).records(v.AttachmentKey)
            self.assertEqual(shown, replace(hidden, placeholder_id=slot.setup_placeholder_id))
            for invalid, code in [(replace(key_query, start=1), 'INVALID_MOTION_TIME'),
                                  (replace(key_query, track=str(uuid4())), 'MISSING_MOTION_TRACK'),
                                  (replace(key_query, limit=257), 'RESOURCE_LIMIT')]:
                with self.assertRaises(zipzi.SdkFailure) as failure:
                    session.query(invalid)
                self.assertEqual(failure.exception.code, code)
            self.assertEqual(session.query(replace(key_query, offset=10)).value,
                             {'records': (), 'next_offset': None})
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(delete(track.id, keys[1]), write(0.5, str(uuid4())))
            self.assertEqual(session.query(key_query).records(v.AttachmentKey), (shown,))

            with session.draft() as draft:
                draft.apply(delete(track.id, keys[1]))
                self.assertEqual(draft.query(key_query).records(v.AttachmentKey), ())
            session.undo()
            path = Path(folder) / 'slot.zipzi'
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            all_keys = replace(key_query, start=None, end=None, limit=2)
            page = session.query(all_keys)
            self.assertEqual([k.id for k in page.records(v.AttachmentKey)], keys[:2])
            last = session.query(replace(all_keys, offset=page.value['next_offset']), source=page.source)
            self.assertEqual(last.value['next_offset'], None)
            self.assertEqual([k.id for k in last.records(v.AttachmentKey)], keys[2:])
            self.assertEqual(session.query(key_query).records(v.AttachmentKey), (shown,))
            all_tracks = session.query(tracks_query).records(v.MotionTrackSummary)
            self.assertEqual(tuple(t for t in all_tracks if t.id != track.id), tracks)
            general = session.query(v.QueryCollection(kind=v.ObjectKind.MOTION_TRACK, offset=0, limit=256))
            self.assertEqual({r['address']['id'] for r in general.value['records']}, {t.id for t in all_tracks})
            general_keys = session.query(v.QueryCollection(kind=v.ObjectKind.MOTION_KEY, offset=0, limit=256))
            self.assertEqual(len(general_keys.value['records']), sum(t.key_count for t in all_tracks))
            direct = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION_KEY, id=shown.id),)))
            self.assertEqual(direct.records(v.AttachmentKey), (shown,))

    def test_clip_frame_sampling_resolves_exclusive_slot_switches(self):
        import json
        from zipzi.docs.recipes import read_all
        fixture = ROOT / 'fixtures/spine_compat/dating/timed-tracks.json'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(fixture, v.ImportFormat.SPINE) as job:
                job.wait()
            clip, = session.query(v.QueryCollection(kind=v.ObjectKind.MOTION, offset=0, limit=1)).records(v.MotionClip)
            slots = session.query(v.QueryCollection(kind=v.ObjectKind.SLOT, offset=0, limit=16)).records(v.Slot)
            slot = next(s for s in slots if s.setup_placeholder_id)
            original, = slot.members
            original_mesh, = session.query(v.QueryObjects(addresses=(
                v.ObjectAddress(kind=v.ObjectKind.MESH, id=original.mesh_id),))).records(v.Mesh)
            address = v.ObjectAddress(kind=v.ObjectKind.SLOT, id=slot.id)
            with session.draft() as draft:
                added, = draft.apply(v.CommandCreateMeshUnder(under=address, spec=v.MeshCreateSpec(
                    name='Closed eyes', texture_asset_id=original_mesh.texture_asset_id.object_id,
                    geometry=v.MeshGeometry(vertex_ids=original_mesh.vertex_ids, positions=original_mesh.base_positions,
                                            uvs=original_mesh.uvs, triangles=original_mesh.triangles))))
                alternate = added['created']
                authored, = draft.query(v.QueryObjects(addresses=(address,))).records(v.Slot)
                blink = next(p.id for p in authored.placeholders if p.id != slot.setup_placeholder_id)
                draft.apply(v.CommandPutMotion(value=replace(clip, looping=False, fps=30)),
                            v.CommandMotionCurve(clip=clip.id, edit=v.MotionCurveEditWriteSlotAttachment(
                                slot=slot.id, time=9/30, placeholder_id=blink)),
                            v.CommandMotionCurve(clip=clip.id, edit=v.MotionCurveEditWriteSlotAttachment(
                                slot=slot.id, time=15/30, placeholder_id=None)))

            def frames(times, unit):
                sample = v.SampleInputClip(clip=clip.id, unit=unit, times=times)
                with session.samples(v.SampleRequest(input=sample, bones=v.BoneSelection())) as job:
                    job.wait()
                    with job.blob() as blob:
                        return json.loads(read_all(blob))['frames']

            def selection(frame):
                state = next(s for s in frame['slots'] if s['slot_id'] == slot.id)
                visible = {d['id'] for d in frame['geometry']['drawables'] if d['visible']}
                self.assertEqual(visible.intersection({original.mesh_id, alternate}),
                                 {state['mesh_id']} if state['mesh_id'] else set())
                self.assertEqual(state['member_id'], state['mesh_id'])
                self.assertTrue(frame['bones'])
                return state['placeholder_id'], state['mesh_id']

            samples = frames((0, 8.5, 9, 14.5, 15, 60), v.MotionTimeUnit.FRAMES)
            self.assertEqual([selection(f) for f in samples],
                             [(slot.setup_placeholder_id, original.mesh_id)] * 2 + [(blink, alternate)] * 2 +
                             [(None, None)] * 2)
            self.assertEqual(samples[-1]['animation']['time'], clip.duration)
            self.assertEqual(frames((0.3,), v.MotionTimeUnit.SECONDS)[0], samples[2])
            from zipzi.inspection import _one as single_pose, observe_framed, scan_interval
            clip_pose = v.SampleInputClip(clip=clip.id, unit=v.MotionTimeUnit.FRAMES, times=(8.5, 9, 15))
            self.assertEqual(
                single_pose(clip_pose, 1),
                v.SampleInputClip(clip=clip.id, unit=v.MotionTimeUnit.FRAMES, times=(9,)),
            )
            clip_scan = scan_interval(
                session,
                lambda t: v.SampleInputClip(clip=clip.id, unit=v.MotionTimeUnit.FRAMES, times=(t,)),
                0.0,
                15.0,
                budget=3,
            )
            self.assertEqual([s['position'] for s in clip_scan['samples']], [0.0, 7.5, 15.0])
            with self.assertRaises(ValueError):
                scan_interval(session, lambda _: clip_pose, 0.0, 15.0, budget=2)
            if 'gpu_observation' in runtime.capabilities():
                from zipzi.docs.recipes import observation_packets
                pose = clip_pose
                view = v.ObservationView(width=64, height=64, roi=(-4, -4, 16, 4))
                with session.observe(pose, view) as job:
                    job.wait()
                    with job.blob() as blob:
                        packets = observation_packets(read_all(blob))
                for (header, png), cpu in zip(packets, (samples[1], samples[2], samples[4]), strict=True):
                    position = cpu['animation']['motion_positions'][0]
                    self.assertEqual(header['motion_position']['motion_id'], position['motion_id'])
                    self.assertEqual(header['motion_position']['loop_index'], position['loop_index'])
                    for field in ('local_time', 'period', 'cycle_origin'):
                        self.assertAlmostEqual(header['motion_position'][field], position[field], places=7)
                    visible = {d['id'] for d in header['drawable_bounds'] if d['visible']}
                    selected = selection(cpu)[1]
                    self.assertEqual(visible.intersection({original.mesh_id, alternate}), {selected} if selected else set())
                    self.assertTrue(png.startswith(b'\x89PNG'))
                query = v.SpatialQueryBounds(
                    targets=(
                        v.ObjectTargetMesh(value=original.mesh_id),
                        v.ObjectTargetMesh(value=alternate),
                    )
                )
                framed = list(observe_framed(session, pose, view, query))
                self.assertEqual([f['status'] for f, _ in framed], ['fixed', 'fixed', 'fixed'])
                for (_, packet), cpu in zip(framed, (samples[1], samples[2], samples[4]), strict=True):
                    self.assertIsNotNone(packet)
                    header, png = packet
                    self.assertAlmostEqual(
                        header['motion_position']['local_time'],
                        cpu['animation']['motion_positions'][0]['local_time'],
                        places=7,
                    )
                    self.assertTrue(png.startswith(b'\x89PNG'))
                followed = list(observe_framed(session, pose, view, query, follow=True))
                self.assertEqual([f['status'] for f, _ in followed], ['follow', 'follow', 'previous'])
            fresh, = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip.id),))).records(v.MotionClip)
            with session.draft() as draft:
                draft.apply(v.CommandPutMotion(value=replace(fresh, looping=True)))
            summary, = session.query(v.QueryMotionSummaries(clip=clip.id, offset=0, limit=1)).records(v.MotionSummary)
            tail, seam = frames((summary.duration + 0.5/30, summary.loop_period), v.MotionTimeUnit.SECONDS)
            self.assertEqual(selection(tail), (None, None))
            self.assertEqual(selection(seam), (slot.setup_placeholder_id, original.mesh_id))
            self.assertEqual(seam['animation']['motion_positions'][0]['loop_index'], 1)

    def test_constraint_keys_validate_physics_and_hold_ik_switches(self):
        import json
        from zipzi.docs.recipes import read_all
        fixture = ROOT / 'fixtures/spine_compat/dating/timed-tracks.json'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.import_project(fixture, v.ImportFormat.SPINE) as job:
                job.wait()

            def records(kind, cls):
                return session.query(v.QueryCollection(kind=kind, offset=0, limit=16)).records(cls)

            clip, = records(v.ObjectKind.MOTION, v.MotionClip)
            physics, = records(v.ObjectKind.SKELETAL_CONSTRAINT, v.RigConstraint)
            root = next(r.bone.id for r in records(v.ObjectKind.BONE, v.BoneRecord) if r.bone.name == 'root')
            ik = replace(physics, id=str(uuid4()), name='Aim', target=root, setup={},
                         kind=v.ConstraintKindIk(scale_y=v.ScaleYMode.NONE))

            def write(owner, channel, time, value):
                return v.MotionCurveEditWriteConstraintKey(constraint=owner.id, channel=channel,
                    track_id=str(uuid4()), key_id=str(uuid4()), time=time, value=value)

            def command(edit):
                return v.CommandMotionCurve(clip=clip.id, edit=edit)

            first = write(ik, v.ConstraintChannel.STRETCH, 0.5, 0)
            mass = write(physics, v.ConstraintChannel.MASS, 0, 1)
            damping = write(physics, v.ConstraintChannel.DAMPING, 1, 0)
            with session.draft() as draft:
                draft.apply(v.CommandRig(edit=v.RigEditCreateConstraint(constraint=ik)),
                    command(first), command(write(ik, first.channel, 1, 1)),
                    command(write(ik, first.channel, 0, 1)), command(write(ik, first.channel, 0.75, None)),
                    command(mass), command(damping))
                root_query = v.QueryFunctionDefinition(definition='rig/' + ik.id)
                detail = draft.query(root_query).value
                instance = draft.query(v.QueryFunctionInstance(instance='rig/' + ik.id)).value
                self.assertEqual(instance['binding']['phase'], 'skeletal')
                self.assertEqual(detail['session_outputs'], ('pose',))
                binding = instance['applications'][0]['target']['binding']
                self.assertEqual(binding['target'], root)
                self.assertEqual(binding['bones'], ik.bones)
            self.assertEqual(session.query(root_query).value, detail)

            keyed, = records(v.ObjectKind.MOTION, v.MotionClip)
            stretch = next(track for track in keyed.tracks if track.id == first.track_id)
            self.assertEqual([s.end.value for s in stretch.content.segments], [0, 0, 1])
            self.assertTrue(all(isinstance(s.curve, v.MotionCurveStepped) for s in stretch.content.segments))
            sample = v.SampleRequest(function_target=ik.id, input=v.SampleInputAnimation(times=(0.25, 0.65, 0.9),
                motions=((clip.id, 0),), physics=True), queries=(v.SpatialQueryBoneConstraints(),))
            with session.samples(sample) as job:
                job.wait()
                with job.blob() as blob:
                    frames = json.loads(read_all(blob))["frames"]
            switches = []
            for frame in frames:
                row = next(r for r in frame["spatial"][0]["value"] if r["constraint_id"] == ik.id)
                trace = frame["function_trace"]
                step, = [s for s in trace["rig"]["solvers"] if s["applied"]["constraint_id"] == ik.id]
                self.assertEqual(step["applied"], row)
                self.assertEqual(len(step["before"]), len(ik.bones))
                self.assertTrue(any(s["kind"] == "rig_constraint" for s in trace["sources"]))
                switches.append(next(c["value"] for c in row["channels"] if c["channel"] == "stretch"))
            self.assertEqual(switches, [1, 0, 0])
            for key, bad_value in [(mass, 0), (damping, -0.01)]:
                ref = v.MotionKeyRef(track_id=key.track_id, key_id=key.key_id)
                for edit in (write(physics, key.channel, 0.25, bad_value), v.MotionCurveEditMoveKeys(value=(
                        v.MotionKeyMove(key=ref, point=v.MotionPoint(time=0.5, value=bad_value)),))):
                    with self.assertRaises(zipzi.SdkFailure) as error, session.draft() as draft:
                        draft.apply(command(edit))
                    self.assertEqual(error.exception.code, 'INVALID_MOTION_VALUE')
            switch_key = v.MotionKeyRef(track_id=first.track_id, key_id=first.key_id)
            for kind in (v.MotionInterpolation.STEPPED, v.MotionInterpolation.LINEAR):
                result = session.query(v.QueryMotionIntervals(clip=clip.id, keys=(switch_key,),
                    action=v.MotionIntervalActionInterpolation(kind=kind)))
                report = v.MotionIntervalReport.from_wire(result.value)
                self.assertEqual(report.intervals[0].error is None, kind == v.MotionInterpolation.STEPPED)
                self.assertEqual(report.batch_error is None, kind == v.MotionInterpolation.STEPPED)
            with self.assertRaises(zipzi.SdkFailure) as error, session.draft() as draft:
                draft.apply(command(v.MotionCurveEditInterpolation(keys=(switch_key,), kind=v.MotionInterpolation.LINEAR)))
            self.assertEqual(error.exception.code, 'UNSUPPORTED_BONE_INTERPOLATION')
            self.assertEqual(records(v.ObjectKind.MOTION, v.MotionClip), (keyed,))

    def test_padding_rejects_image_used_only_by_another_mesh_sequence(self):
        import json
        fixture = ROOT / 'fixtures/spine_compat/dating'
        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'sequence.json'
            source = json.loads((fixture / 'timed-tracks.json').read_text())
            source['skeleton']['images'] = '.'
            path.write_text(json.dumps(source))
            for name in ('tile0.png', 'tile1.png'):
                (path.parent / name).write_bytes((fixture / 'tile.png').read_bytes())
            session = runtime.sessions.create()
            with session.import_project(path, v.ImportFormat.SPINE) as job:
                job.wait()
            def collection(kind):
                return session.query(v.QueryCollection(kind=kind, offset=0, limit=16))
            target = str(uuid4())
            original, = collection(v.ObjectKind.MESH).records(v.Mesh)
            sequence = original.sequence
            assert sequence is not None
            asset = sequence.frames[1].asset
            self.assertNotEqual(asset, sequence.frames[sequence.setup].asset)
            geometry = v.MeshGeometry(vertex_ids=original.vertex_ids, positions=original.base_positions,
                                      uvs=original.uvs, triangles=original.triangles)
            with session.draft() as draft:
                draft.apply(v.CommandCreateMeshUnder(under=v.ObjectAddress(kind=v.ObjectKind.PART,
                    id=original.part_id), spec=v.MeshCreateSpec(id=target, name='Pad me',
                    texture_asset_id=asset, geometry=geometry)))
            before = session.info()
            assets = collection(v.ObjectKind.ASSET)
            with self.assertRaises(zipzi.SdkFailure) as error, session.draft() as draft:
                draft.apply(v.CommandPadMeshTexture(mesh=target, margins=(2, 0, 0, 0)))
            self.assertEqual(error.exception.code, 'SHARED_TEXTURE')
            self.assertEqual(collection(v.ObjectKind.ASSET), assets)
            self.assertEqual(session.info(), before)
            # The sequence mesh owns its setup page. Its own frame follows the new UVs.
            with session.draft() as draft:
                draft.apply(v.CommandPadMeshTexture(mesh=original.id, margins=(2, 0, 0, 0)))
            mesh = next(m for m in collection(v.ObjectKind.MESH).records(v.Mesh) if m.id == original.id)
            self.assertNotEqual(mesh.uvs, original.uvs)
            updated = mesh.sequence
            assert updated is not None
            self.assertEqual(updated.frames[sequence.setup].uvs, mesh.uvs)
            self.assertEqual(updated.frames[1], sequence.frames[1])

    def test_static_and_playback_diagnostics_preserve_track_identity(self):
        from zipzi.docs import recipes
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, _, _ = recipes.create_scene(session)
            sample_clip = recipes.create_linear_motion(session, parameter)
            motion, = session.query(v.QueryObjects(addresses=(
                v.ObjectAddress(kind=v.ObjectKind.MOTION, id=sample_clip),))).records(v.MotionClip)
            clip_id = str(uuid4())
            tracks = tuple(replace(motion.tracks[0], id=str(uuid4()),
                content=v.TrackContentNumeric(before_first=v.BeforeFirst.EVALUATE, initial=v.MotionKey(id=str(uuid4()), time=0, value=0), segments=())) for _ in range(2))
            with session.draft() as draft:
                draft.apply(v.CommandCreateMotion(value=replace(motion, id=clip_id, name="Imported motion",
                                                                track_order=(), tracks=tracks)))
                draft.apply(*(v.CommandMotion(edit=v.MotionEditSetTrackTarget(
                    id=t.id, target=v.MotionTrackTargetUnresolved(category="Parameter", runtime_id="missing"),
                )) for t in tracks))
            self.assert_rejected(session, 'READ_ONLY_MOTION_TRACK', v.CommandMotionTracks(
                clip=clip_id, sharing=v.TrackSharing.REJECT, changes=(v.TrackChangeReplaceContent(
                    track=tracks[0].id, content=replace(tracks[0].content,
                        initial=replace(tracks[0].content.initial, value=0.5)),
                ),),
            ))
            first = session.query(v.QueryAnimationDiagnostics(offset=0, limit=1)).value
            last = session.query(v.QueryAnimationDiagnostics(offset=first['next_offset'], limit=1)).value
            static = {row['object_id']: v.AnimationIssue.from_wire(row) for row in (*first['issues'], *last['issues'])}
            self.assertEqual(set(static), {track.id for track in tracks})
            report = recipes.sample_animation(session, (0.,), motions=((clip_id, 0.),))
            frame = report['frames'][0]['animation']
            self.assertEqual({row['object_id']: v.AnimationIssue.from_wire(row) for row in frame['diagnostics']}, static)
            self.assertNotIn("coverage", frame)
            self.assertTrue(all(issue.owner_id == clip_id and issue.reference == "missing"
                                and issue.code == v.AnimationIssueCode.UNRESOLVED_MOTION
                                for issue in static.values()))

    def test_expression_source_scene_roundtrips_through_existing_payload(self):
        source_key = 'ZipziSourceScene'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, expression, track, key = (str(uuid4()) for _ in range(4))
            scene = v.MotionClip(
                id=expression, name='Source pose', duration=0.25, fps=32,
                looping=False, restricted_beziers=True, track_order=(track,),
                tracks=(v.TrackData(
                    id=track, binding=v.TrackBindingProperty(key=v.PropertyKeyParameter(parameter=parameter), contribution=v.Contribution.ABSOLUTE),
                    content=v.TrackContentNumeric(before_first=v.BeforeFirst.EVALUATE, initial=v.MotionKey(id=key, time=0, value=0.5), segments=()), extensions={},
                ),), events=(), extensions={'VendorLayout': {'row': 2}}, meta_extensions={},
            )
            value = v.ExpressionAsset(
                id=expression, name='Face', entries=(),
                extensions={source_key: scene.to_wire(), 'Vendor': {'opaque': [1, '保留']}},
                opaque_source_ids={parameter: 'Driver'}, opaque_source_content_hash='a' * 64,
            )
            address = v.ObjectAddress(kind=v.ObjectKind.EXPRESSION, id=expression)
            request = v.QueryObjects(addresses=(address,))

            def assert_payload(view, expected, expected_scene):
                actual, = view.query(request).records(v.ExpressionAsset)
                self.assertEqual(v.MotionClip.from_wire(actual.extensions[source_key]), expected_scene)
                self.assertEqual(replace(actual, extensions={
                    **actual.extensions, source_key: expected_scene.to_wire(),
                }), expected)

            with session.draft() as draft:
                draft.apply(create(parameter, 'Driver'), v.CommandCreateExpression(value=value))
                assert_payload(draft, value, scene)
            assert_payload(session, value, scene)

            updated_scene = replace(scene, tracks=(replace(scene.tracks[0],
                content=replace(scene.tracks[0].content, initial=replace(scene.tracks[0].content.initial, value=0.75))),))
            updated = replace(value, extensions={**value.extensions, source_key: updated_scene.to_wire()})
            with session.draft() as draft:
                draft.apply(v.CommandPutExpression(value=updated))
            assert_payload(session, updated, updated_scene)

            before = session.info()
            for invalid_scene in (None, replace(updated_scene, id=str(uuid4())).to_wire()):
                invalid = replace(updated, extensions={**updated.extensions, source_key: invalid_scene})
                with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
                    draft.apply(v.CommandPutExpression(value=invalid))
                self.assertEqual(failure.exception.code, 'INVALID_EXPRESSION_SOURCE_SCENE')
                self.assertEqual(session.info(), before)
            assert_payload(session, updated, updated_scene)

    def test_motion_source_range_keeps_the_existing_metadata_payload(self):
        key = 'ZipziSourceKeyRange'
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, clip, track, start, end = (str(uuid4()) for _ in range(5))
            original = v.MotionClip(
                id=clip, name='Cropped motion', duration=1, fps=30, looping=False,
                restricted_beziers=True, track_order=(track,), events=(), extensions={},
                tracks=(v.TrackData(
                    id=track, binding=v.TrackBindingProperty(key=v.PropertyKeyParameter(parameter=parameter), contribution=v.Contribution.ABSOLUTE),
                    content=v.TrackContentNumeric(before_first=v.BeforeFirst.EVALUATE, initial=v.MotionKey(id=start, time=-0.25, value=0),
                    segments=(v.MotionSegment(
                        end=v.MotionKey(id=end, time=1.5, value=1), curve=v.MotionCurveLinear(),
                        frame_step=v.MotionFrameStepOff(),
                    ),)), extensions={},
                ),),
                meta_extensions={key: {'start': -0.25, 'end': 1.5}},
            )
            request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))

            def read():
                return session.query(request).records(v.MotionClip)[0]

            with session.draft() as draft:
                draft.apply(create(parameter, 'Driver'), v.CommandCreateMotion(value=original))
            self.assertEqual(read(), original)
            with session.draft() as draft:
                draft.apply(v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditScaleTime(duration=2)))
            scaled = read()
            self.assertEqual(scaled.meta_extensions[key], {'start': -0.5, 'end': 3})
            self.assertEqual((scaled.tracks[0].content.initial.time, scaled.tracks[0].content.segments[0].end.time), (-0.5, 3))
            session.undo()
            self.assertEqual(read(), original)

            invalid = replace(original, meta_extensions={**original.meta_extensions, key: None})
            with self.assertRaises(zipzi.SdkFailure) as failure, session.draft() as draft:
                draft.apply(v.CommandPutMotion(value=invalid))
            self.assertEqual(failure.exception.code, 'INVALID_MOTION_SOURCE_RANGE')
            self.assertEqual(read(), original)

    def test_captured_keys_and_loop_events(self):
        from zipzi.docs import recipes
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, _, _ = recipes.create_scene(session)
            source = recipes.create_linear_motion(session, parameter)
            def read(clip):
                return session.query(v.QueryObjects(addresses=(v.ObjectAddress(
                    kind=v.ObjectKind.MOTION, id=clip),))).records(v.MotionClip)[0]
            original = read(source).tracks[0]
            key = v.MotionKeyRef(track_id=original.id, key_id=original.content.initial.id)
            with session.draft() as draft:
                draft.apply(v.CommandMotionCurve(clip=source, edit=v.MotionCurveEditEasingPreset(
                    keys=(key,), preset=v.MotionEasingPreset.CUBIC_OUT)),
                    v.CommandMotionCurve(clip=source, edit=v.MotionCurveEditFrameStep(
                    keys=(key,), frame_step=v.MotionFrameStepEveryFrames(frames=3))))
            captured = read(source).tracks[0]
            interval, = captured.content.segments
            clip, track = str(uuid4()), str(uuid4())
            keys = tuple(v.MotionPasteKey(id=str(uuid4()), point=v.MotionPoint(time=k.time, value=k.value),
                        incoming=incoming) for k, incoming in ((captured.content.initial, None), (interval.end, interval)))
            paste = v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditPasteKeys(
                track=track, target=v.MotionTrackTargetProperty(key=captured.binding.key), time_offset=0.5, keys=keys))
            with session.draft() as draft:
                draft.apply(v.CommandMotionCurve(clip=source, edit=v.MotionCurveEditMoveKeys(value=(
                    v.MotionKeyMove(key=key, point=v.MotionPoint(time=0, value=0)),))),
                    v.CommandMotion(edit=v.MotionEditCreate(id=clip, name='Copy', registration_id=str(uuid4()),
                        destination=v.MotionContainerRoot())), paste)
            result, = read(clip).tracks
            self.assertEqual((result.content.initial.id, result.content.initial.value, result.content.initial.time), (keys[0].id, -20, 0.5))
            end, = result.content.segments
            self.assertEqual((end.end.id, end.end.time, end.frame_step), (keys[1].id, 1.5, interval.frame_step))
            self.assertEqual(end.curve.preset, interval.curve.preset)
            self.assertAlmostEqual(end.curve.control1.time, interval.curve.control1.time + 0.5)
            before = session.query(v.QuerySummary())
            with self.assertRaises(zipzi.SdkFailure), session.draft() as draft:
                draft.apply(paste)
            self.assertEqual(session.query(v.QuerySummary()), before)
            with session.draft() as draft:
                for value, time in [('start', 0), ('middle', 0.5), ('excluded end', 1)]:
                    draft.apply(v.CommandMotion(edit=v.MotionEditSetEvent(clip=clip,
                        event=v.MotionEvent(id=str(uuid4()), time=time, value=value, extensions={}))))
            request = v.QueryMotionRangeEvents(clip=clip, start=0, end=1,
                from_=v.AnimationRangeProgress(cycle=0, local=0.5),
                to=v.AnimationRangeProgress(cycle=3, local=0), include_start=True)
            crossed = v.AnimationRangeEvents.from_wire(session.query(request).value)
            self.assertEqual([e.value for e in crossed.tail], ['middle'])
            self.assertEqual([e.value for e in crossed.head], ['start'])
            self.assertEqual((crossed.full_cycles, [e.value for e in crossed.cycle_events]), (2, ['start', 'middle']))
            with self.assertRaises(zipzi.SdkFailure) as err:
                session.query(replace(request, end=0))
            self.assertEqual(err.exception.code, 'INVALID_EVENT_RANGE')
            refs = tuple(v.MotionKeyRef(track_id=track, key_id=k.id) for k in keys)
            rows = v.MotionIntervalReport.from_wire(session.query(v.QueryMotionIntervals(
                clip=clip, keys=refs, action=v.MotionIntervalActionInterpolation(kind=v.MotionInterpolation.LINEAR))).value)
            self.assertEqual(rows.intervals[0].end, keys[1].id)
            self.assertEqual(rows.intervals[1].error.code, 'NO_OUTGOING_INTERVAL')
            before = session.query(v.QuerySummary())
            draft = session.draft()
            draft.apply(v.CommandMotion(edit=v.MotionEditDeleteClip(clip=clip)))
            impact = v.AnimationDeletionImpact.from_wire(draft.query(v.QueryAnimationDeletionImpact(source=clip)).value)
            self.assertTrue({clip, track, keys[0].id, keys[1].id}.issubset(node.id for node in impact.removed))
            draft.cancel()
            self.assertEqual(session.query(v.QuerySummary()), before)


    def test_metadata_read_modify_write_preserves_other_root_fields(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            part = str(uuid4())
            with session.draft() as draft:
                draft.apply(v.CommandCreatePart(value=v.Part(
                    id=part, runtime_id=part, name='owner', parent_id='', enabled=True, draw_order=0)))
                roots = draft.query(v.QueryMetadata()).value
                draft.apply(
                    v.CommandEditorState(value=v.EditorState(objects={part: v.ObjectEditorState(hidden_in_editor=True)})),
                    v.CommandDisplayInfo(value=replace(v.DisplayInfo.from_wire(roots['display_info']),
                        parameters=(), extensions={'vendor': {'keep': True}})),
                    v.CommandModelSettings(value=replace(v.Model3Settings.from_wire(roots['model3_settings']),
                        layout={'CenterX': 1., 'Width': 2.}, extensions={'vendor': 'keep'})),
                )
            published = session.query(v.QueryMetadata())
            with session.draft() as draft:
                snapshot = draft.query(v.QueryMetadata())
                self.assertEqual(snapshot.source, v.QuerySourceDraft(value=draft.source))
                editor = v.EditorState.from_wire(snapshot.value['editor_state'])
                display = v.DisplayInfo.from_wire(snapshot.value['display_info'])
                model = v.Model3Settings.from_wire(snapshot.value['model3_settings'])
                draft.apply(
                    v.CommandEditorState(value=replace(editor, objects={part: replace(editor.objects[part], locked=True)})),
                    v.CommandDisplayInfo(value=replace(display, parts=())),
                    v.CommandModelSettings(value=replace(model, layout={**model.layout, 'CenterX': 3.})),
                )
                after = draft.query(v.QueryMetadata())
                self.assertEqual(session.query(v.QueryMetadata()).value, published.value)
                with self.assertRaises(zipzi.SdkFailure) as stale:
                    session.query(v.QueryMetadata(), source=snapshot.source)
                self.assertEqual(stale.exception.code, 'STALE_SOURCE')
            result = session.query(v.QueryMetadata())
            self.assertEqual(result.value, after.value)
            editor = v.EditorState.from_wire(result.value['editor_state'])
            self.assertTrue(editor.objects[part].locked)
            self.assertTrue(editor.objects[part].hidden_in_editor)
            display = v.DisplayInfo.from_wire(result.value['display_info'])
            self.assertEqual(display.parameters, ())
            self.assertEqual(display.parts, ())
            self.assertEqual(display.extensions, {'vendor': {'keep': True}})
            model = v.Model3Settings.from_wire(result.value['model3_settings'])
            self.assertEqual(model.layout, {'CenterX': 3., 'Width': 2.})
            self.assertEqual(model.extensions, {'vendor': 'keep'})
            with self.assertRaises(TypeError):
                result.value['editor_state']['objects'][part]['locked'] = False
            with self.assertRaises(zipzi.SdkFailure) as stale:
                session.query(v.QueryMetadata(), source=published.source)
            self.assertEqual(stale.exception.code, 'STALE_SOURCE')

    def test_rejected_batch_admission_keeps_draft_usable_and_cancellable(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            for method in ('apply', 'apply_async'):
                with self.subTest(method=method):
                    draft = session.draft()
                    source = draft.source
                    with self.assertRaises(zipzi.SdkFailure) as rejected:
                        getattr(draft, method)(*([create()] * 4097))
                    self.assertEqual(rejected.exception.code, 'RESOURCE_LIMIT')
                    self.assertEqual(draft.state, 'ready')
                    self.assertEqual(draft.source, source)
                    draft.apply(create())
                    live_source = v.QuerySourceDraft(value=draft.source)
                    draft.cancel()
                    with self.assertRaises(zipzi.SdkFailure) as ended:
                        session.query(v.QuerySummary(), source=live_source)
                    self.assertEqual(ended.exception.code, 'DRAFT_ENDED')
            self.assertEqual(session.query(v.QuerySummary()).value['parameters'], 0)

    def test_incomplete_and_released_blob_admission_preserve_candidate(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            asset = str(uuid4())
            with session.draft() as draft, runtime.blob(4) as blob:
                draft.apply(v.CommandCreateAsset(id=asset, name='pixel'))
                source = draft.source
                with self.assertRaises(zipzi.SdkFailure) as rejected:
                    draft.replace_image_blob(asset, blob, width=1, height=1)
                self.assertEqual(rejected.exception.code, 'INCOMPLETE_BLOB')
                self.assertEqual(draft.state, 'ready')
                self.assertEqual(draft.source, source)
                blob.append(0, b'\xff\x00\x00\xff')
                blob.seal()
                draft.replace_image_blob(asset, blob, width=1, height=1)
                source = draft.source
                blob.close()
                with self.assertRaises(zipzi.SdkFailure) as rejected:
                    draft.replace_image_blob(asset, blob, width=1, height=1)
                self.assertEqual(rejected.exception.code, 'BLOB_NOT_FOUND')
                self.assertEqual(draft.state, 'ready')
                self.assertEqual(draft.source, source)
            with session.image_blob(asset) as blob:
                self.assertEqual(blob.read(0, 4), b'\xff\x00\x00\xff')

    def test_accepted_failure_ends_candidate_on_host_and_client(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            draft = session.draft()
            source = v.QuerySourceDraft(value=draft.source)
            id = str(uuid4())
            with self.assertRaises(zipzi.SdkFailure) as rejected:
                draft.apply(create(id), create(id))
            self.assertEqual(rejected.exception.details['draft_state'], 'ended')
            self.assertEqual(draft.state, 'ended')
            draft.cancel()
            with self.assertRaises(zipzi.SdkFailure) as ended:
                session.query(v.QuerySummary(), source=source)
            self.assertEqual(ended.exception.code, 'DRAFT_ENDED')
            self.assertEqual(session.query(v.QuerySummary()).value['parameters'], 0)

    def test_draft_operations_observe_candidates_ended_by_detach(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            candidates = [session.draft() for _ in range(3)]
            session.detach()
            operations = (
                lambda draft: draft.preview(create()),
                lambda draft: draft.query(v.QuerySummary()),
                lambda draft: draft.cancel(),
            )
            for draft, operation in zip(candidates, operations):
                with self.subTest(operation=operation):
                    with self.assertRaises(zipzi.SdkFailure) as ended:
                        operation(draft)
                    self.assertEqual(ended.exception.code, 'DRAFT_ENDED')
                    self.assertEqual(draft.state, 'ended')
                    draft.cancel()

    def test_motion_recipe_samples_at_reported_playback_local_time(self):
        from zipzi.docs import recipes
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, _, _ = recipes.create_scene(session)
            clip = recipes.create_linear_motion(session, parameter)
            before = session.info()
            times = (0., .25, .5, .75, 1.)
            report = recipes.sample_animation(session, times, motions=((clip, 0.),))
            for requested, frame in zip(times, report['frames']):
                animation = frame['animation']
                position, = animation['motion_positions']
                expected_local = max(0., requested - 1. / 60.)
                self.assertAlmostEqual(position['local_time'], expected_local, places=5)
                self.assertAlmostEqual(animation['parameters'][parameter], -20. + 40. * expected_local, places=4)
            after = session.info()
            self.assertEqual(after['version'], before['version'])
            self.assertEqual(after['history'], before['history'])
            parameter_value, = session.query(v.QueryObjects(addresses=(
                v.ObjectAddress(kind=v.ObjectKind.PARAMETER, id=parameter),
            ))).records(v.Parameter)
            self.assertEqual(parameter_value.default_value, 0)

    def test_linked_curves_survive_save_export_and_local_edit_undo(self):
        from zipzi.docs import recipes
        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory:
            session = runtime.sessions.create()
            parameter, _, _ = recipes.create_scene(session)
            idle = recipes.create_linear_motion(session, parameter)
            happy = str(uuid4())
            with session.draft("Duplicate motion") as draft:
                draft.apply(v.CommandMotion(edit=v.MotionEditDuplicateClip(
                    source=idle, id=happy, name="Happy", registration_id=str(uuid4()),
                    destination=v.MotionContainerRoot())))

            def track(clip_id):
                address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip_id)
                clip, = session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)
                return clip.tracks[0]

            source, target = track(idle).id, track(happy).id
            with session.draft("Link curves") as draft:
                draft.apply(v.CommandMotionCurve(clip=happy, edit=v.MotionCurveEditShare(
                    track=target, source_track=source)))
            path = Path(directory) / 'linked.zipzi'
            with session.save(path) as job:
                self.assertTrue(job.wait(timeout=10)['published'])
            with session.open(path) as job:
                job.wait(timeout=10)
            with session.draft("Shared key") as draft:
                draft.apply(v.CommandMotionCurve(clip=idle, edit=v.MotionCurveEditInsertKey(
                    track=source, id=str(uuid4()), time=0.5, value=10)))
            self.assertEqual(track(happy).content.segments[0].end.value, 10)
            with session.export(Path(directory) / 'runtime', v.ExportFormat.RUNTIME) as job:
                receipt = job.wait(timeout=30)['receipt']
            self.assertTrue(any('shared curves' in note for note in receipt['notices']))
            with session.draft("Local key") as draft:
                draft.apply(v.CommandMotionCurve(clip=happy, edit=v.MotionCurveEditMakeIndependent(track=target)),
                            v.CommandMotionCurve(clip=happy, edit=v.MotionCurveEditInsertKey(
                                track=target, id=str(uuid4()), time=0.25, value=5)))
            self.assertEqual((len(track(idle).content.segments), len(track(happy).content.segments)), (2, 3))
            session.undo()
            self.assertEqual((len(track(idle).content.segments), len(track(happy).content.segments)), (2, 2))
            with session.draft("Shared again") as draft:
                draft.apply(v.CommandMotionCurve(clip=happy, edit=v.MotionCurveEditInsertKey(
                    track=target, id=str(uuid4()), time=0.25, value=4)))
            self.assertEqual(track(idle).content.segments[0].end.value, 4)

    def test_motion_curve_modes_presets_steps_and_history_roundtrip(self):
        import math
        from zipzi.docs import recipes
        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, _, _ = recipes.create_scene(session)
            clip_id = recipes.create_linear_motion(session, parameter)
            address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip_id)

            def read_clip():
                clip, = session.query(v.QueryObjects(addresses=(address,))).records(v.MotionClip)
                return clip

            original = read_clip()
            key = v.MotionKeyRef(track_id=original.tracks[0].id,
                                 key_id=original.tracks[0].content.initial.id)
            with session.draft("Cubic Out on threes") as draft:
                draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditEasingPreset(
                    keys=(key,), preset=v.MotionEasingPreset.CUBIC_OUT)))
                draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditFrameStep(
                    keys=(key,), frame_step=v.MotionFrameStepEveryFrames(frames=3))))
            curve = read_clip().tracks[0].content.segments[0]
            self.assertIsInstance(curve.curve, v.MotionCurveBezier)
            self.assertEqual(curve.curve.preset, v.MotionEasingPreset.CUBIC_OUT)
            self.assertEqual(curve.frame_step.frames, 3)
            report = recipes.sample_animation(session, (0., .05, .15, .25, .45, 1.),
                                               motions=((clip_id, 0.),))
            for frame in report['frames']:
                animation = frame['animation']
                local = animation['motion_positions'][0]['local_time']
                quantized = math.floor(local * original.fps / 3) * 3 / original.fps
                expected = -20. + 40. * (1. - (1. - quantized) ** 3)
                self.assertAlmostEqual(animation['parameters'][parameter], expected, places=4)
            session.undo()
            self.assertEqual(read_clip(), original)
            session.redo()
            self.assertEqual(read_clip().tracks[0].content.segments[0], curve)
            with session.draft("Auto Smooth") as draft:
                draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditInterpolation(
                    keys=(key,), kind=v.MotionInterpolation.AUTO_SMOOTH)))
            automatic = read_clip().tracks[0].content.segments[0]
            self.assertIsInstance(automatic.curve, v.MotionCurveAutoSmooth)
            self.assertEqual(automatic.frame_step.frames, 3)
            with tempfile.TemporaryDirectory(prefix='zipzi-curves-') as directory:
                path = Path(directory) / 'curves.zipzi'
                definition = read_clip()
                with session.save(path) as job:
                    self.assertTrue(job.wait(timeout=10)['published'])
                with session.open(path) as job:
                    job.wait(timeout=10)
                self.assertEqual(read_clip(), definition)
                before = session.version
                destination = Path(directory) / 'runtime'
                with session.export(destination, v.ExportFormat.RUNTIME) as job:
                    receipt = job.wait(timeout=30)['receipt']
                self.assertTrue(receipt['published'])
                self.assertTrue(any('Frame Step' in note for note in receipt['notices']))
                self.assertEqual(session.version, before)
                self.assertEqual(read_clip(), definition)
                import json
                report = json.loads((destination / 'export-report.json').read_text())
                summary = report['motion_baking'][clip_id]
                self.assertEqual(summary['auto_smooth_segments'], 1)
                self.assertEqual(summary['frame_step_intervals'], 1)
                self.assertGreater(summary['output_segments'], 1)

    def test_installed_recipes_complete_authoring_pagination_sampling_and_save(self):
        from zipzi.docs import recipes
        with self.factory() as runtime, tempfile.TemporaryDirectory(prefix='zipzi-recipes-') as directory:
            session = runtime.sessions.create()
            parameter, mesh, asset = recipes.create_scene(session)
            with session.draft('More parameters') as draft:
                draft.apply(create(), create())
            self.assertEqual(len(recipes.list_parameters(session, page_size=1)), 3)
            updated = recipes.rename_parameter(session, parameter, 'Head angle')
            self.assertEqual(updated.name, 'Head angle')
            history = session.info()['history']
            self.assertEqual(history['undo_steps'], 3)
            self.assertEqual(len(recipes.sample_animation(session, (0., .1))['frames']), 2)
            self.assertEqual(session.info()['history'], history)
            with session.image_blob(asset) as image:
                self.assertEqual(recipes.read_all(image), bytes((255, 0, 0, 255)))
            path = Path(directory) / 'recipe.zipzi'
            with session.save(path) as job:
                receipt = job.wait(timeout=10)
            self.assertTrue(receipt['published'])
            self.assertIsInstance(receipt['durable'], bool)
            self.assertIsInstance(receipt['warnings'], tuple)
            with session.open(path) as job: job.wait(timeout=10)
            selection = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
            self.assertEqual(session.query(selection).records(v.Mesh)[0].name, 'Triangle')

    def test_open_or_attach_recipe_reuses_paths_cleans_up_failures_and_guides_describe(self):
        from zipzi.docs import recipes

        self.assertIn('open_or_attach', zipzi.describe('Sessions').documentation)
        self.assertIn('discard_modified=True', zipzi.describe('Session.open').documentation)
        with self.factory() as runtime, tempfile.TemporaryDirectory(prefix='zipzi-open-attach-') as directory:
            root = Path(directory)
            project = root / 'scene.zipzi'
            # Create and save a project, then close its session so it is closed on the host.
            seed = runtime.sessions.create()
            _, mesh, _ = recipes.create_scene(seed)
            with seed.save(project) as job:
                self.assertTrue(job.wait(timeout=10)['published'])
            seed.close()

            # Keep an unrelated unsaved user session open; open_or_attach must never overwrite it.
            user_doc = runtime.sessions.create()
            user_param, _, _ = recipes.create_scene(user_doc)
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id])

            with self.assertRaises(ValueError):
                recipes.open_or_attach(runtime, Path('relative.zipzi'))
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id])

            # Opening a missing project must not leak a blank resident Session.
            with self.assertRaises(zipzi.SdkFailure):
                recipes.open_or_attach(runtime, root / 'missing.zipzi')
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id])

            # First open loads into a new Session while preserving hosting order.
            opened, created = recipes.open_or_attach(runtime, project)
            self.assertTrue(created)
            self.assertNotEqual(opened.id, user_doc.id)
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id, opened.id])
            selection = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
            self.assertEqual(opened.query(selection).records(v.Mesh)[0].name, 'Triangle')

            # Make an unsaved edit before re-opening to confirm reattach keeps dirty state.
            with opened.draft('Unsaved rename') as draft:
                draft.apply(v.CommandRename(
                    target=v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),
                    name='Triangle edited',
                ))
            self.assertTrue(opened.info()['dirty'])

            # Re-opening via the same path or an unnormalized / symlink alias reattaches cleanly.
            unnormalized = root / 'sub' / '..' / 'scene.zipzi'
            (root / 'sub').mkdir()
            reattached, created_again = recipes.open_or_attach(runtime, unnormalized)
            self.assertFalse(created_again)
            self.assertEqual(reattached.id, opened.id)
            self.assertTrue(reattached.info()['dirty'])
            self.assertEqual(reattached.query(selection).records(v.Mesh)[0].name, 'Triangle edited')
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id, opened.id])

            if os.name != 'nt':
                alias = root / 'alias.zipzi'
                alias.symlink_to(project)
                via_link, created_link = recipes.open_or_attach(runtime, alias)
                self.assertFalse(created_link)
                self.assertEqual(via_link.id, opened.id)
                self.assertTrue(via_link.info()['dirty'])
                self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id, opened.id])

            # User document remains untouched; closing opened releases only opened.
            self.assertEqual(recipes.list_parameters(user_doc)[0].id, user_param)
            opened.close(discard_modified=True)
            self.assertEqual([info['session'] for info in runtime.sessions.list()], [user_doc.id])

    def test_open_or_attach_releases_only_an_attachment_it_acquired(self):
        from zipzi.docs.recipes import open_or_attach

        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'owned.zipzi'
            owner = runtime.sessions.create()
            with owner.save(path) as job:
                job.wait(timeout=10)
            parameter = str(uuid4())
            with owner.draft() as draft:
                with draft.apply_async(create(parameter)) as job:
                    borrowed, created = open_or_attach(runtime, path)
                    self.assertFalse(created)
                    self.assertEqual(borrowed.id, owner.id)
                    borrowed.detach()
                    job.wait(timeout=10)
            self.assertEqual(owner.query(query(parameter)).records(v.Parameter)[0].id, parameter)

            owner.detach()
            acquired, created = open_or_attach(runtime, path)
            self.assertFalse(created)
            self.assertEqual(acquired.id, owner.id)
            self.assertTrue(acquired.info()['dirty'])
            acquired.detach()
            with self.assertRaises(zipzi.SdkFailure) as detached:
                owner.info()
            self.assertEqual(detached.exception.code, 'NOT_OWNER')

    def test_open_or_attach_distinguishes_hard_linked_resident_documents(self):
        from zipzi.docs.recipes import open_or_attach

        with self.factory() as runtime, tempfile.TemporaryDirectory() as directory:
            a, b = (Path(directory) / name for name in ('a.zipzi', 'b.zipzi'))
            first = runtime.sessions.create()
            with first.save(a) as job:
                job.wait(timeout=10)
            os.link(a, b)
            second, created = open_or_attach(runtime, b)
            self.assertTrue(created)
            self.assertNotEqual(first.id, second.id)
            with second.draft() as draft:
                draft.apply(create())
            for path, expected, dirty in ((a, first, False), (b, second, True)):
                session, created = open_or_attach(runtime, path)
                self.assertFalse(created)
                self.assertEqual(session.id, expected.id)
                self.assertEqual(session.info()['dirty'], dirty)
            alternate = b.with_name('B.zipzi')
            if alternate.exists():  # Case-insensitive volume.
                session, created = open_or_attach(runtime, alternate)
                self.assertFalse(created)
                self.assertEqual(session.id, second.id)
            else:  # A distinct directory entry on a case-sensitive volume.
                os.link(b, alternate)
                session, created = open_or_attach(runtime, alternate)
                self.assertTrue(created)
                self.assertNotIn(session.id, (first.id, second.id))

    def test_bulk_image_roundtrip_and_frozen_sampling(self):
        import json
        with self.factory() as runtime:
            session = runtime.sessions.create()
            id = str(uuid4())
            with runtime.blob(4) as upload:
                self.assertEqual(upload.append(0, bytes([11,22,33,255])), 4)
                self.assertEqual(upload.seal(), 4)
                with session.draft() as draft:
                    draft.apply(v.CommandCreateAsset(id=id, name='pixel'))
                    draft.replace_image_blob(id, upload, width=1, height=1)
            with session.image_blob(id) as image:
                self.assertEqual(image.info['width'], 1)
                self.assertEqual(image.read(0,4), bytes([11,22,33,255]))
            source = session.source
            request = v.SampleRequest(input=v.SampleInputParameters(values=({}, {})), quality=True)
            with session.samples(request, source=source) as job:
                result = job.wait(timeout=10)
                self.assertEqual(result['source'], source.to_wire())
                with job.blob() as blob:
                    value = json.loads(blob.read(0, blob.length))
                self.assertEqual(len(value['frames']), 2)
                self.assertEqual(value['source'], source.to_wire())
            animation = v.SampleRequest(input=v.SampleInputAnimation(times=(0.,.1)))
            with session.samples(animation) as job:
                job.wait(timeout=10)
                with job.blob() as blob:
                    value = json.loads(blob.read(0, blob.length))
                self.assertEqual(len(value['frames']), 2)
                self.assertIsNotNone(value['frames'][1]['animation'])

    def test_reparent_and_pose_in_animated_warp_space(self):
        import json
        from zipzi.docs.recipes import read_all

        warp, bone, clip, parameter, entry = (str(uuid4()) for _ in range(5))
        parent = v.SpaceParentIdWarp(value=warp)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft("Create pivot") as draft:
                draft.apply(
                    v.CommandCreateParameter(spec=v.ParameterCreateSpec(
                        id=parameter, name="Move", minimum=0., maximum=1., default_value=0.)),
                    v.CommandScene(edit=v.SceneEditCreate(id=warp, name="Lattice",
                        object=v.SceneCreateWarp(bounds=(0., 0., 100., 100.)))),
                    v.CommandScene(edit=v.SceneEditCreate(id=bone, name="Pivot",
                        object=v.SceneCreateBone(origin=v.PreciseVec2(x=25., y=50.)))),
                    v.CommandMotion(edit=v.MotionEditCreate(
                        id=clip, name="Aim", registration_id=entry, destination=v.MotionContainerRoot())))
            with session.draft("Change parent") as draft:
                draft.apply(v.CommandReparentBone(id=bone, parent=parent, parameter_values={parameter: 0.25}))
            query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.BONE, id=bone),))
            record, = session.query(query).records(v.BoneRecord)
            self.assertEqual(record.bone.length, 0.)
            self.assertEqual(record.bone.parent_id, parent)
            self.assertAlmostEqual(record.bone.setup.x, 0.25)
            self.assertAlmostEqual(record.bone.setup.y, 0.5)

            target = v.BonePoseTarget(bone=bone, space=v.BonePoseSpace.WORLD, mode=v.BonePoseMode.SET,
                                      x=40., y=20., rotation=30.)
            with session.draft("Key a pivot") as draft:
                draft.apply(v.CommandWriteBonePose(clip=clip, frame=0., targets=(target,)))
            pose = v.SampleInputClip(clip=clip, unit=v.MotionTimeUnit.FRAMES, times=(0.,))
            with session.samples(v.SampleRequest(input=pose, bones=v.BoneSelection(ids=(bone,)))) as job:
                job.wait(timeout=15)
                with job.blob() as blob:
                    observed, = json.loads(read_all(blob))["frames"][0]["bones"]
            world = observed["world"]
            self.assertAlmostEqual(world["origin"][0], 40., places=4)
            self.assertAlmostEqual(world["origin"][1], 20., places=4)
            self.assertAlmostEqual(math.degrees(math.atan2(*reversed(world["x_axis"]))), 30., places=4)
            self.assertEqual(observed["capabilities"]["nearest_warp"], warp)
            session.undo()
            session.undo()
            record, = session.query(query).records(v.BoneRecord)
            self.assertIsNone(record.bone.parent_id)
            self.assertEqual((record.bone.setup.x, record.bone.setup.y), (25., 50.))

    def test_hierarchy_siblings_and_bone_parent(self):
        part, root, first, second = (str(uuid4()) for _ in range(4))
        setup = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
        def bone(id, name, parent=None):
            return v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                id=id, name=name, length=1, parent_id=v.SpaceParentIdBone(value=parent) if parent else None, inherit=v.Inherit.NORMAL, setup=setup))
        query = v.QueryHierarchySiblings(projection=v.HierarchyProjection.BONE, id=first)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft("Bone tree") as draft:
                draft.apply(v.CommandCreatePart(value=v.Part(id=part, runtime_id=part, name="Actor",
                            parent_id="", enabled=True, draw_order=0)), bone(root, "Root"),
                            bone(second, "Finger10", root), bone(first, "Finger2", root))
                self.assertEqual(draft.query(query).value, (first, second))
                draft.apply(v.CommandReorderSiblings(projection=query.projection, ids=(second,),
                                                     anchor=first, after=False))
            self.assertEqual(session.query(query).value, (second, first))
            with session.draft("Change parent") as draft:
                draft.apply(v.CommandReparentBone(id=second, parent=None))
            self.assertEqual(session.query(query).value, (first,))
            session.undo()
            self.assertEqual(session.query(query).value, (second, first))

    def test_bone_subtree_commands(self):
        source, target, root, middle, tip = (str(uuid4()) for _ in range(5))
        setup = v.BoneLocal(x=2, y=3, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
        def part(id):
            return v.CommandCreatePart(value=v.Part(id=id, runtime_id=id, name=id,
                                                    parent_id="", enabled=True, draw_order=0))
        def bone(id, parent):
            return v.CommandCreateBone(part_id=v.PartId(value=source), bone=v.Bone(
                id=id, name=id, length=1, parent_id=v.SpaceParentIdBone(value=parent) if parent else None, inherit=v.Inherit.NORMAL, setup=setup))
        def siblings(id, projection=v.HierarchyProjection.BONE):
            return v.QueryHierarchySiblings(projection=projection, id=id)
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft("Two parts and a chain") as draft:
                draft.apply(part(source), part(target), bone(root, None), bone(middle, root), bone(tip, middle))
            with session.draft("Duplicate branch") as draft:
                copy = draft.apply(v.CommandDuplicateBoneSubtree(id=middle))[0]["created"]
                self.assertEqual(set(draft.query(siblings(middle)).value), {middle, copy})
                added = set(draft.query(siblings(root, v.HierarchyProjection.PART)).value) - {root, middle, tip, copy}
                self.assertEqual(len(added), 1)
                copied_tip, = added
            with session.draft("Move copied chain") as draft:
                draft.apply(v.CommandMoveBoneSubtree(id=copy, part_id=v.PartId(value=target)))
                self.assertEqual(set(draft.query(siblings(copy, v.HierarchyProjection.PART)).value), {copy, copied_tip})
            with session.draft("Promote child") as draft:
                draft.apply(v.CommandDissolveBone(id=middle))
                self.assertEqual(draft.query(siblings(tip)).value, (tip,))
                self.assertEqual(set(draft.query(siblings(root, v.HierarchyProjection.PART)).value), {root, tip})
            session.undo()
            self.assertEqual(set(session.query(siblings(root, v.HierarchyProjection.PART)).value), {root, middle, tip})

    def test_mesh_creation_targets_and_slot_membership(self):
        import json
        from zipzi.docs.recipes import create_mesh_under

        part, bone, slot, placeholder, warp, existing = (str(uuid4()) for _ in range(6))
        points = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
        geo = v.MeshGeometry(vertex_ids=(0, 1, 2), positions=points, uvs=points, triangles=((0, 1, 2),))
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft("Weapon rig") as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(id=part, runtime_id=part, name="Actor", parent_id="", enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name="Hand", length=1, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=8, y=4, rotation=90, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    v.CommandRig(edit=v.RigEditCreateSlot(id=slot, bone=bone, name="Weapon", placeholders=(v.Placeholder(id=placeholder, name="Weapon"),), setup_placeholder_id=placeholder)),
                    v.CommandScene(edit=v.SceneEditCreate(id=warp, name="Warp", object=v.SceneCreateWarp(), part_id=part)),
                    v.CommandScene(edit=v.SceneEditCreate(id=existing, name="Shield", object=v.SceneCreateMesh(), part_id=part, parent_id=warp)),
                )
            # Direct bone creation adds no slot membership. Non-empty geometry uses local positions.
            cuff = create_mesh_under(session, v.ObjectAddress(kind=v.ObjectKind.BONE, id=bone), "Cuff", geo)
            self.assertEqual(session.query(v.QueryMeshPlacement(mesh=cuff)).value,
                             {"part": part, "parent": {"kind": "bone", "value": bone}, "slot": None})
            record, = session.query(v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=cuff),))).records(v.Mesh)
            self.assertEqual(record.base_positions, points)
            with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=({},)))) as job:
                job.wait(timeout=10)
                with job.blob() as blob:
                    frame = json.loads(blob.read(0, blob.length))["frames"][0]["geometry"]
            positioned = next(m for m in frame["drawables"] if m["id"] == cuff)
            for point, (x, y) in zip(positioned["positions"], [(8, 4), (8, 5), (7, 4)], strict=True):
                self.assertAlmostEqual(point["x"], x, places=5)
                self.assertAlmostEqual(point["y"], y, places=5)
            target = v.ObjectAddress(kind=v.ObjectKind.SLOT, id=slot)
            sword = create_mesh_under(session, target, "Sword", geo)
            with session.draft("Add axe and shield") as draft:
                result, = draft.apply(v.CommandCreateMeshUnder(under=target, spec=v.MeshCreateSpec(name="Axe", geometry=geo)))
                axe = result["created"]
                self.assertEqual(draft.query(v.QueryMeshPlacement(mesh=axe)).value["slot"], slot)
                draft.apply(v.CommandRig(edit=v.RigEditAddMeshToSlot(mesh=existing, slot=slot)))
            self.assertEqual(session.query(v.QueryMeshPlacement(mesh=existing)).value,
                             {"part": part, "parent": {"kind": "warp", "value": warp}, "slot": slot})
            def read_slot():
                obj, = session.query(v.QueryObjects(addresses=(target,))).records(v.Slot)
                return obj
            self.assertEqual(read_slot().setup_placeholder_id, placeholder)
            self.assertEqual(len(read_slot().placeholders), 3)
            session.undo()
            self.assertEqual(len(read_slot().placeholders), 1)
            self.assertIsNone(session.query(v.QueryMeshPlacement(mesh=existing)).value["slot"])
            self.assertEqual(session.query(v.QueryMeshPlacement(mesh=sword)).value["slot"], slot)
            session.redo()
            with session.draft("Clear setup") as draft:
                draft.apply(v.CommandRig(edit=v.RigEditSetSlotPlaceholder(slot=slot, placeholder=None)))
            create_mesh_under(session, target, "Spear", geo)
            self.assertIsNone(read_slot().setup_placeholder_id)
            skin, = session.query(v.QueryCollection(kind=v.ObjectKind.SKIN, offset=0, limit=8)).records(v.SkinRecord)
            with session.draft("Remove fallback") as draft:
                draft.apply(v.CommandRig(edit=v.RigEditSetDefaultSkin(skin=None)))
            before = session.query(v.QuerySummary()).content
            with self.assertRaises(zipzi.SdkFailure) as rejected:
                create_mesh_under(session, target, "Mace", geo)
            self.assertEqual(rejected.exception.code, "SELECT_MAPPING_SKIN")
            self.assertEqual(session.query(v.QuerySummary()).content, before)
            with session.draft("Choose skin") as draft:
                result, = draft.apply(v.CommandCreateMeshUnder(under=target, skin=skin.skin.id,
                    spec=v.MeshCreateSpec(name="Mace", geometry=geo)))
                self.assertEqual(draft.query(v.QueryMeshPlacement(mesh=result["created"])).value["slot"], slot)
            delete_axe = v.DeletionRequest(roots=(v.DeletionTargetMesh(value=axe),))
            with session.draft("Delete axe") as draft:
                draft.apply(v.CommandDelete(request=delete_axe))
            with self.assertRaises(zipzi.SdkFailure) as deleted:
                session.query(v.QueryMeshPlacement(mesh=axe))
            self.assertEqual(deleted.exception.code, "MISSING_MESH")
            self.assertEqual(session.query(v.QueryMeshPlacement(mesh=sword)).value["slot"], slot)
            session.undo()
            self.assertEqual(session.query(v.QueryMeshPlacement(mesh=axe)).value["slot"], slot)

    def test_mesh_records_candidate_samples_and_history(self):
        import json

        with self.factory() as runtime:
            session = runtime.sessions.create()
            mesh, asset = str(uuid4()), str(uuid4())
            vertices = (42, 7, 99)
            positions = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
            geometry = v.MeshGeometry(vertex_ids=vertices, positions=positions, uvs=positions,
                                      triangles=(vertices,))
            selection = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
            with session.draft('Create textured mesh') as draft:
                draft.apply(v.CommandCreateAsset(id=asset, name='pixel'),
                    v.CommandReplaceImage(id=asset, input=v.ImageInputRgba(width=1,height=1,bytes=(255,0,0,255))),
                    v.CommandCreateMesh(spec=v.MeshCreateSpec(id=mesh, name='Triangle',
                        geometry=geometry, texture_asset_id=asset)))
            original = session.query(selection)
            self.assertEqual(v.Mesh.from_wire(original.value['records'][0]['value']).vertex_ids, vertices)
            with session.image_blob(asset) as previous, session.draft('Vertex and pixels') as draft:
                draft.apply(v.CommandVertexPositions(mesh=mesh, updates=((7, v.Vec2(x=2,y=0)),)),
                    v.CommandReplaceImage(id=asset, input=v.ImageInputRgba(width=1,height=1,bytes=(0,0,255,255))))
                self.assertEqual(session.query(selection), original)
                candidate = v.QuerySourceDraft(value=draft.source)
                request = v.SampleRequest(input=v.SampleInputParameters(values=({},)), quality=True)
                with session.samples(request, source=candidate) as job:
                    job.wait(timeout=10)
                    with job.blob() as blob:
                        report = json.loads(blob.read(0, blob.length))
                frame = report['frames'][0]
                self.assertEqual(report['source'], candidate.to_wire())
                self.assertEqual(frame['geometry']['drawables'][0]['positions'][1]['x'], 2)
                self.assertIsNotNone(frame['quality'])
                self.assertEqual(previous.read(0,4), bytes((255,0,0,255)))
            self.assertEqual(session.info()['history']['undo_steps'], 2)
            session.undo()
            self.assertEqual(session.query(selection).content, original.content)
            with session.image_blob(asset) as restored:
                self.assertEqual(restored.read(0,4), bytes((255,0,0,255)))
            session.redo()
            with session.image_blob(asset) as restored:
                self.assertEqual(restored.read(0,4), bytes((0,0,255,255)))

    def test_event_cursors_are_independent_and_reads_do_not_publish(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            first = v.Version.from_wire(session.subscribe()['cursor'])
            id = str(uuid4())
            with session.draft() as draft:
                draft.apply(create(id))
            second = v.Version.from_wire(session.subscribe()['cursor'])
            session.query(query(id))
            self.assertEqual(session.events(second), ())
            session.undo()
            session.redo()
            first_read = session.events(first)
            self.assertEqual([event['kind'] for event in first_read], ['commit','undo','redo'])
            self.assertEqual([event['kind'] for event in session.events(second)], ['undo','redo'])
            self.assertEqual(session.events(first), first_read)

    def test_observation_uses_explicit_view_and_bulk_png(self):
        import json
        import struct
        with self.factory() as runtime:
            expected_backend = os.environ.get('ZIPZI_TEST_OBSERVATION_BACKEND')
            if expected_backend:
                self.assertIn('gpu_observation', runtime.capabilities())
            elif 'gpu_observation' not in runtime.capabilities():
                self.skipTest('CPU-only host')
            session = runtime.sessions.create()
            source = session.source
            view = v.ObservationView(width=32, height=32, roi=(-1.,-1.,1.,1.))
            with session.observe(v.SampleInputParameters(values=({},)), view) as job:
                job.wait(timeout=30)
                with job.blob() as blob:
                    payload = blob.read(0,blob.length)
            length, = struct.unpack('>I',payload[:4])
            info = json.loads(payload[4:4+length])
            self.assertEqual(info['source'], source.to_wire())
            if expected_backend:
                self.assertEqual(info['adapter_backend'].split(' (')[0], expected_backend)
                self.assertTrue(info['adapter_name'])
            self.assertEqual(payload[4+length:4+length+8], b'\x89PNG\r\n\x1a\n')
            from zipzi.docs.recipes import observation_packets
            packets = observation_packets(payload)
            self.assertEqual(packets[0][0]['source'], source.to_wire())
            self.assertEqual(packets[0][0]['alpha_mode'], 'premultiplied')
            self.assertTrue(packets[0][1].startswith(b'\x89PNG\r\n\x1a\n'))
            with self.assertRaises(ValueError): observation_packets(payload[:-1])

    def test_import_psd_replaces_content_and_captures_resources(self):
        import shutil
        from zipzi.docs.recipes import export_psd_with_model_sampling, read_all

        with self.factory() as runtime, tempfile.TemporaryDirectory(prefix='zipzi-import-') as directory:
            source=Path(directory)/'input.psd'
            shutil.copyfile(ROOT/'crates/zipzi-psd/tests/fixtures/layered.psd',source)
            session=runtime.sessions.create()
            with session.draft() as draft: draft.apply(create())
            before=session.version
            with session.import_project(source,v.ImportFormat.PSD) as job:
                result=job.wait(timeout=10)
            self.assertEqual(result['kind'],'imported')
            self.assertEqual(session.version.generation,before.generation+1)
            self.assertEqual(session.info()['history']['undo_steps'],0)
            self.assertTrue(session.info()['dirty'])
            with self.assertRaises(zipzi.SdkFailure) as failure:
                session.save(source)
            self.assertEqual(failure.exception.code,'INVALID_DESTINATION')
            source.unlink()
            meshes = v.QueryCollection(kind=v.ObjectKind.MESH, offset=0, limit=16)
            layer, = session.query(meshes).records(v.Mesh)
            self.assertIs(layer.texture_repeat, False)
            original = session.info()
            destination = Path(directory) / 'runtime'
            with self.assertRaises(zipzi.SdkFailure) as failure:
                session.export(destination, v.ExportFormat.RUNTIME)
            self.assertEqual(failure.exception.code, 'TEXTURE_SAMPLING_NOT_REPRESENTABLE')
            self.assertFalse(destination.exists())

            exported = export_psd_with_model_sampling(session, destination)
            self.assertTrue(exported['receipt']['published'])
            self.assertEqual(session.info(), original)
            self.assertEqual(session.query(meshes).records(v.Mesh), (layer,))
            with session.save(Path(directory)/'imported.zipzi') as job:
                self.assertTrue(job.wait(timeout=10)['published'])

            playback = runtime.sessions.create()
            with playback.import_project(destination / 'model.model3.json', v.ImportFormat.MODEL3) as job:
                job.wait(timeout=10)
            restored, = playback.query(meshes).records(v.Mesh)
            self.assertEqual(restored.runtime_id, layer.runtime_id)
            with playback.image_blob(restored.texture_asset_id.object_id) as pixels:
                self.assertEqual((pixels.info['width'], pixels.info['height']), (2, 2))
                self.assertEqual(read_all(pixels), bytes((255, 20, 30, 255)) * 4)

            with session.draft('Tile the artwork') as draft:
                draft.apply(v.CommandPutMesh(value=replace(layer, texture_repeat=True)))
            tiled = session.info()
            with self.assertRaises(zipzi.SdkFailure) as failure:
                export_psd_with_model_sampling(session, Path(directory) / 'tiled')
            self.assertEqual(failure.exception.code, 'TEXTURE_SAMPLING_NOT_REPRESENTABLE')
            self.assertFalse((Path(directory) / 'tiled').exists())
            self.assertEqual(session.info(), tiled)

    def test_collection_capabilities_share_exact_published_and_draft_sources(self):
        with self.factory() as runtime:
            session=runtime.sessions.create()
            part=str(uuid4())
            with session.draft() as draft:
                draft.apply(v.CommandCreatePart(value=v.Part(id=part,runtime_id=part,name='owner',parent_id='',enabled=True,draw_order=0)))
            baseline=session.source
            query=v.QueryCollectionCapabilities(target=v.CollectionTargetOrganization(value=v.OrganizationCollectionPartMembers(part_id=part)))
            before=session.query(query)
            draft=session.draft()
            draft.apply(v.CommandEditorState(value=v.EditorState(objects={part:v.ObjectEditorState(locked=True)})))
            after=draft.query(query)
            self.assertNotEqual(before.value['create'],after.value['create'])
            self.assertEqual(session.query(query).value,before.value)
            draft.publish()
            self.assertEqual(session.query(query).value,after.value)
            with self.assertRaises(zipzi.SdkFailure) as failure:
                session.query(query,source=baseline)
            self.assertEqual(failure.exception.code,'STALE_SOURCE')

    def test_summary_and_runtime_id_preserve_the_wire_snapshot(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            summary = session.query(v.QuerySummary())
            self.assertEqual(summary.source, session.source)
            self.assertEqual(summary.value['id'], session.info()['document_id'])
            self.assertEqual(summary.value['parameters'], 0)
            with self.assertRaises(TypeError):
                summary.value['setup']['label'] = 'cannot mutate'
            with session.draft() as draft:
                for view in (session, draft):
                    result = view.query(v.QueryParameterRuntimeId(runtime_id='available'))
                    self.assertIsNone(result.value)
                    self.assertEqual(result.content, summary.content)
                    with self.assertRaises(zipzi.SdkFailure) as error:
                        view.query(v.QueryParameterRuntimeId(runtime_id=''))
                    self.assertEqual(error.exception.code, 'INVALID_ID')

    def test_competing_drafts_history_and_exact_query_source(self):
        with self.factory() as runtime:
            session=runtime.sessions.create()
            baseline=session.source
            first=session.draft(); second=session.draft()
            id=str(uuid4()); first.apply(create(id))
            first.publish()
            self.assertEqual(session.query(query(id)).value['records'][0]['value']['name'],'p')
            with self.assertRaises(zipzi.SdkFailure) as caught: second.apply(create())
            self.assertEqual(caught.exception.code,'STALE_SOURCE'); self.assertEqual(second.state,'ended')
            session.undo(); session.redo()
            with self.assertRaises(zipzi.SdkFailure): session.query(v.QuerySummary(),source=baseline)
            self.assertEqual(session.info()['history']['undo_steps'],1)

    def test_preview_refusal_preserves_last_candidate_ordinary_failure_ends_it(self):
        with self.factory() as runtime:
            session=runtime.sessions.create(); draft=session.draft(); id=str(uuid4())
            draft.apply(create(id)); previous=draft.source
            with self.assertRaises(zipzi.SdkFailure): draft.preview(v.CommandRename(target=v.ObjectAddress(kind=v.ObjectKind.PARAMETER,id='missing'),name='bad'))
            self.assertEqual(draft.source,previous); self.assertEqual(draft.state,'ready')
            self.assertEqual(draft.query(query(id)).value['records'][0]['value']['name'],'p')
            draft.preview(v.CommandRename(target=v.ObjectAddress(kind=v.ObjectKind.PARAMETER,id=id),name='good'))
            self.assertEqual(draft.source.sequence,previous.sequence+1)
            with self.assertRaises(zipzi.SdkFailure): draft.apply(create(id))
            self.assertEqual(draft.state,'ended')
            self.assertEqual(session.info()['history']['undo_steps'],0)

    def test_pagination_rejects_an_old_source_after_publication(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            ids = [str(uuid4()) for _ in range(3)]
            with session.draft() as draft:
                draft.apply(*(create(id) for id in ids))
            page = session.query(v.QueryCollection(kind=v.ObjectKind.PARAMETER, offset=0, limit=2))
            self.assertEqual([item['address']['id'] for item in page.value['records']], ids[:2])
            continuation = v.QueryCollection(kind=v.ObjectKind.PARAMETER,
                                             offset=page.value['next_offset'], limit=2)
            last = session.query(continuation, source=page.source)
            self.assertEqual([item['address']['id'] for item in last.value['records']], ids[2:])
            self.assertIsNone(last.value['next_offset'])
            session.undo()
            with self.assertRaises(zipzi.SdkFailure) as failure:
                session.query(continuation, source=page.source)
            self.assertEqual(failure.exception.code, 'STALE_SOURCE')

    def test_detach_preserves_dirty_session_until_explicit_close(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                draft.apply(create())
            source = session.source
            session.detach()
            with self.assertRaises(zipzi.SdkFailure):
                session.query(v.QuerySummary(), source=source)
            reattached = runtime.sessions.attach(session.id)
            self.assertEqual(reattached.source, source)
            self.assertTrue(reattached.info()['dirty'])
            with self.assertRaises(zipzi.SdkFailure) as failure:
                reattached.close()
            self.assertEqual(failure.exception.code, 'UNSAVED_CHANGES')
            reattached.close(discard_modified=True)
            self.assertFalse(runtime.sessions.list())

    def test_patch_mesh_and_rectangle_grid_geometry_y_down_uvs(self):
        from zipzi.docs import recipes

        geo = recipes.rectangle_grid_geometry((-10.0, -20.0, 30.0, 40.0), columns=2, rows=3)
        self.assertEqual(len(geo.vertex_ids), 12)
        self.assertEqual(len(geo.triangles), 12)
        # Bottom-left has v=1 and top-right has v=0.
        self.assertEqual((geo.positions[0], geo.uvs[0]), (v.Vec2(x=-10.0, y=-20.0), v.Vec2(x=0.0, y=1.0)))
        self.assertEqual((geo.positions[-1], geo.uvs[-1]), (v.Vec2(x=30.0, y=40.0), v.Vec2(x=1.0, y=0.0)))
        with self.assertRaises(ValueError):
            recipes.rectangle_grid_geometry((0.0, 0.0, 0.0, 1.0))
        for columns in (0, True, 1.5, 32768):
            with self.assertRaises(ValueError):
                recipes.rectangle_grid_geometry((0.0, 0.0, 1.0, 1.0), columns=columns)

        with self.factory() as runtime:
            session = runtime.sessions.create()
            part_id, asset_id, mesh_id = str(uuid4()), str(uuid4()), str(uuid4())
            with session.draft('Create and patch mesh') as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=part_id, runtime_id=part_id, name='Plants',
                        parent_id='', enabled=True, draw_order=0.0,
                    )),
                    v.CommandCreateAsset(id=asset_id, name='leaf'),
                    v.CommandCreateMesh(spec=v.MeshCreateSpec(
                        id=mesh_id, name='Leaf', texture_asset_id=asset_id, geometry=geo,
                    )),
                )
            original, = session.query(
                v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),))
            ).records(v.Mesh)
            with session.draft('Patch mesh metadata') as draft:
                draft.apply(v.CommandPutMesh(value=replace(original, raw_blend_mode=16)))
                draft.apply(v.CommandPatchMesh(
                    id=mesh_id,
                    patch=v.MeshPatch(
                        name='LeafPatched',
                        part_id=part_id,
                        draw_order=12.5,
                        enabled=False,
                        double_sided=True,
                    ),
                ))
            mesh, = session.query(
                v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),))
            ).records(v.Mesh)
            self.assertEqual(mesh.name, 'LeafPatched')
            self.assertEqual(mesh.part_id, part_id)
            self.assertEqual(mesh.draw_order, 12.5)
            self.assertFalse(mesh.enabled)
            self.assertTrue(mesh.double_sided)
            self.assertEqual(mesh.vertex_ids, geo.vertex_ids)
            self.assertEqual(mesh.raw_blend_mode, 16)
            with session.draft('Change blend and subdivide a quad') as draft:
                draft.apply(v.CommandPatchMesh(id=mesh_id, patch=v.MeshPatch(blend_mode=v.BlendMode.ADDITIVE)))
                quad_id = str(uuid4())
                draft.apply(v.CommandCreateMesh(spec=v.MeshCreateSpec(
                    id=quad_id, name='Quad', texture_asset_id=asset_id,
                    geometry=recipes.rectangle_grid_geometry((0.0, 0.0, 1.0, 1.0)),
                )))
                draft.apply(v.CommandRectangleGrid(mesh=quad_id, columns=2, rows=2))
            mesh, quad = session.query(v.QueryObjects(addresses=tuple(
                v.ObjectAddress(kind=v.ObjectKind.MESH, id=key) for key in (mesh_id, quad_id)
            ))).records(v.Mesh)
            self.assertIsNone(mesh.raw_blend_mode)
            self.assertEqual(mesh.blend_mode, v.BlendMode.ADDITIVE)
            self.assertEqual(len(quad.vertex_ids), 9)

    def test_unpinned_read_retries_transient_stale_source_once(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            stale = session.source
            with session.draft('Advance revision') as draft:
                draft.apply(create())
            # Explicit stale source MUST still fail with STALE_SOURCE.
            with self.assertRaises(zipzi.SdkFailure) as pinned:
                session.query(v.QuerySummary(), source=stale)
            self.assertEqual(pinned.exception.code, 'STALE_SOURCE')

            # Unpinned read (source=None) retries once if a concurrent publication invalidates the first source.
            original_call = runtime._call
            calls = {'query': 0}

            def racing_call(operation, *args, **kwargs):
                if isinstance(operation, v.OperationQuery):
                    calls['query'] += 1
                    if calls['query'] == 1:
                        session.undo()  # Invalidate the captured source before dispatch.
                return original_call(operation, *args, **kwargs)

            runtime._call = racing_call
            try:
                snap = session.query(v.QuerySummary())
            finally:
                runtime._call = original_call
            self.assertEqual(calls['query'], 2)
            self.assertEqual(snap.source, session.source)
            self.assertEqual(snap.value['parameters'], 0)

    def test_async_mutation_save_open_and_captured_pixels(self):
        with self.factory() as runtime, tempfile.TemporaryDirectory(prefix='zipzi-project-') as directory:
            session=runtime.sessions.create(); draft=session.draft(); id=str(uuid4())
            with draft.apply_async(create(id)) as job:
                job.wait(timeout=5)
            asset=str(uuid4())
            draft.apply(v.CommandCreateAsset(id=asset,name='pixel'),v.CommandReplaceImage(id=asset,input=v.ImageInputRgba(width=1,height=1,bytes=(255,0,0,255))))
            draft.publish()
            path=Path(directory)/'native.zipzi'
            info = session.info()
            self.assertIsNone(info['document_version'])
            self.assertFalse(info['upgrade_pending'])
            with session.save(path) as job:
                receipt = job.wait(timeout=10)
                self.assertTrue(receipt['published'])
                self.assertEqual(receipt['document_version'], info['save_document_version'])
            self.assertEqual(session.info()['document_version'], info['save_document_version'])
            self.assertFalse(session.info()['dirty'])
            session.undo(); self.assertTrue(session.info()['dirty'])
            session.redo(); self.assertFalse(session.info()['dirty'])
            with session.open(path) as job: self.assertEqual(job.wait(timeout=10)['kind'],'opened')
            self.assertEqual(session.info()['history']['undo_steps'],0)
            self.assertEqual(session.query(query(id)).value['records'][0]['value']['name'],'p')


    def test_write_mesh_deform_key_without_a_rig(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            mesh, asset, clip, entry, track, key = (str(uuid4()) for _ in range(6))
            vertices = (42, 7, 99)
            positions = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
            offset = v.Vec2(x=2, y=0)
            with session.draft('Mesh deform') as draft:
                draft.apply(
                    v.CommandCreateAsset(id=asset, name='pixel'),
                    v.CommandCreateMesh(spec=v.MeshCreateSpec(id=mesh, name='Triangle', texture_asset_id=asset,
                        geometry=v.MeshGeometry(vertex_ids=vertices, positions=positions, uvs=positions,
                                                triangles=(vertices,)))),
                    v.CommandMotion(edit=v.MotionEditCreate(
                        id=clip, name='Deform', registration_id=entry, destination=v.MotionContainerRoot())),
                    v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteMeshDeformKey(
                        mesh=mesh, vertex_id=42, track_id=track, key_id=key, time=0.5, offset=offset)),
                )
            request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))
            motion, = session.query(request).records(v.MotionClip)
            deform, = (t for t in motion.tracks if t.binding.key == v.PropertyKeyMeshGeometry(mesh=mesh))
            sample, = deform.content.keys
            self.assertEqual((deform.id, sample.id), (track, key))
            self.assertEqual(sample.vertex_offsets, (v.MeshVertexOffset(vertex_id=42, offset=offset),))

            read = session.query(v.QueryMeshDeformSample(clip=clip,mesh=mesh,vertex_id=42,time=0.5))
            self.assertEqual(v.MeshDeformSample.from_wire(read.value),v.MeshDeformSample(
                space=v.MeshDeformSpace.MESH_LOCAL,base=positions[0],offset=offset))

    def test_write_weighted_mesh_key_with_independent_skinning(self):
        with self.factory() as runtime:
            session = runtime.sessions.create()
            part, bone, mesh, asset, clip, entry, track, key = (str(uuid4()) for _ in range(8))
            vertices = (42, 7, 99)
            positions = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
            with session.draft('Mesh and bone') as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=part, name='Actor', runtime_id=part, parent_id='', enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name='Root', length=1, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    v.CommandCreateAsset(id=asset, name='pixel'),
                    v.CommandCreateMesh(spec=v.MeshCreateSpec(
                        id=mesh, name='Triangle', texture_asset_id=asset,
                        geometry=v.MeshGeometry(vertex_ids=vertices, positions=positions, uvs=positions,
                                                triangles=(vertices,)))),
                )
            mesh_request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),))
            geometry, = session.query(mesh_request).records(v.Mesh)
            bone_parent = v.SpaceParentIdBone(value=bone)
            with session.draft('Rigid bone parent') as draft:
                draft.apply(v.CommandPutMesh(value=replace(geometry, part_id=part, parent_id=bone_parent)))
            geometry, = session.query(mesh_request).records(v.Mesh)
            self.assertEqual(geometry.parent_id, bone_parent)
            binding = v.MeshSkinning(vertices=tuple(
                v.MeshSkinVertex(vertex_id=vertex, influences=(v.MeshSkinInfluence(
                    id=82, bind=v.BoneInfluence(bone_id=bone, local=point, weight=1)),))
                for vertex, point in zip(vertices, positions, strict=True)
            ))
            offset = v.Vec2(x=1, y=2)
            with session.draft('Weighted deform') as draft:
                draft.apply(
                    v.CommandPutMesh(value=replace(geometry, parent_id=None)),
                    v.CommandSetMeshSkinning(mesh=mesh, binding=binding),
                    v.CommandMotion(edit=v.MotionEditCreate(
                        id=clip, name='Deform', registration_id=entry, destination=v.MotionContainerRoot())),
                    v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteMeshInfluenceDeformKey(
                        mesh=mesh, vertex_id=42, influence_id=82, track_id=track, key_id=key,
                        time=0.5, offset=offset)),
                )
            geometry, = session.query(mesh_request).records(v.Mesh)
            self.assertEqual(geometry.skinning, binding)
            request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))
            motion, = session.query(request).records(v.MotionClip)
            deform, = (t for t in motion.tracks if t.binding.key == v.PropertyKeyMeshGeometry(mesh=mesh))
            sample, = deform.content.keys
            self.assertEqual(sample.id, key)
            self.assertEqual(sample.influence_offsets, (v.MeshInfluenceOffset(
                vertex_id=42, influence_id=82, offset=offset),))

            read = session.query(v.QueryMeshDeformSample(clip=clip,mesh=mesh,vertex_id=42,influence_id=82,time=0.5))
            self.assertEqual(v.MeshDeformSample.from_wire(read.value),v.MeshDeformSample(
                space=v.MeshDeformSpace.BONE_LOCAL,base=v.Vec2(x=0,y=0),offset=offset))


class LocalLifecycle(Lifecycle,unittest.TestCase):
    def test_skeletal_objects_use_native_ids_without_a_rig(self):
        with zipzi.local() as runtime:
            session = runtime.sessions.create()
            part, bone, second_bone, slot, placeholder, skin, control = (str(uuid4()) for _ in range(7))
            point = v.Vec2(x=4, y=5)
            influence = v.MeshSkinInfluence(id=31, bind=v.BoneInfluence(bone_id=bone, local=point, weight=1))
            shape = v.ControlShape(vertex_ids=(42,), vertices=(point,), kind=v.ControlKindPoint(rotation=15),
                                   skinning=v.MeshSkinning(vertices=(v.MeshSkinVertex(
                                       vertex_id=42, influences=(influence,)),)))
            with session.draft('Author skeletal objects') as draft:
                draft.apply(
                    v.CommandRig(edit=v.RigEditCreateSkin(id=skin, name='Default')),
                    v.CommandCreatePart(value=v.Part(
                        id=part, name='Actor', runtime_id=part, parent_id='', enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name='Root', length=1, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=second_bone, name='Second root', length=1, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=8, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    v.CommandRig(edit=v.RigEditCreateSlot(
                        id=slot, bone=bone, name='Control slot', placeholders=(v.Placeholder(id=placeholder, name='Control slot'),), setup_placeholder_id=placeholder)),
                    v.CommandRig(edit=v.RigEditCreateControlShape(
                        id=control, name='Point', slot=slot, shape=shape)),
                    v.CommandRig(edit=v.RigEditSetSkinMapping(
                        skin=skin, slot=slot, placeholder=placeholder,
                        target=v.SkinMappingTargetControl(value=control))),
                    v.CommandRig(edit=v.RigEditSetSlotColor(slot=slot, color=(0.5, 1, 0.25, 1))),
                )
            def record(kind, identity, value_type):
                request = v.QueryObjects(addresses=(v.ObjectAddress(kind=kind, id=identity),))
                value, = session.query(request).records(value_type)
                return value
            for identity in (bone, second_bone):
                root = record(v.ObjectKind.BONE, identity, v.BoneRecord)
                self.assertEqual(root.part_id, v.PartId(value=part))
                self.assertIsNone(root.bone.parent_id)
            self.assertEqual(record(v.ObjectKind.SLOT, slot, v.Slot).color, (0.5, 1, 0.25, 1))
            self.assertEqual(record(v.ObjectKind.SKIN, skin, v.SkinRecord).skin.entries[0].target_id, control)
            record_value = record(v.ObjectKind.CONTROL_SHAPE, control, v.SlotMemberControl)
            self.assertEqual(record_value.shape, shape)
            self.assertIn(record_value, record(v.ObjectKind.SLOT, slot, v.Slot).members)

    def test_write_bone_keys_in_empty_motion(self):
        with zipzi.local() as runtime:
            session = runtime.sessions.create()
            part, bone, clip, entry, track, first, second = (str(uuid4()) for _ in range(7))
            with session.draft('Bone motion') as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=part, name='Arm', runtime_id=part, parent_id='', enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name='Forearm', length=20, inherit=v.Inherit.NORMAL,
                        setup=v.BoneLocal(x=0, y=0, rotation=20, scale_x=1, scale_y=1, shear_x=0, shear_y=0))),
                    v.CommandMotion(edit=v.MotionEditCreate(
                        id=clip, name='Wave', registration_id=entry, destination=v.MotionContainerRoot())),
                )
                for key, time, offset in [(first, 0.25, 10), (second, 0.5, 30), (str(uuid4()), 0.5, 35)]:
                    draft.apply(v.CommandMotionCurve(clip=clip, edit=v.MotionCurveEditWriteBoneKey(
                        bone=bone, channel=v.BoneChannel.ROTATION, track_id=track, key_id=key,
                        time=time, value=offset)))
            request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),))
            motion, = session.query(request).records(v.MotionClip)
            channel, = motion.tracks
            self.assertEqual((channel.id, channel.content.initial.id, channel.content.initial.value), (track, first, 10))
            segment, = channel.content.segments
            self.assertEqual((segment.end.id, segment.end.value), (second, 35))

    def test_author_and_reopen_bone_parameter_binding(self):
        with zipzi.local() as runtime, tempfile.TemporaryDirectory() as directory:
            session = runtime.sessions.create()
            part, bone, parameter, binding, axis, first, last = (str(uuid4()) for _ in range(7))
            setup = v.BoneLocal(x=0, y=0, rotation=20, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
            def track(end):
                return v.SceneTrackProperties(value=v.ShapeSamples(
                    target=v.SpaceParentIdBone(value=bone), domain=False,
                    ports={"rotation": "turn"},
                    outputs={"turn": v.ColumnScalar(unit=v.Unit.DEGREES, values=(setup.rotation, end))}))
            with session.draft('Bone parameter binding') as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=part, name='Arm', runtime_id=part, parent_id='', enabled=True, draw_order=0)),
                    v.CommandCreateBone(part_id=v.PartId(value=part), bone=v.Bone(
                        id=bone, name='Forearm', length=20, inherit=v.Inherit.NORMAL, setup=setup)),
                    create(parameter, 'Sleeve'),
                    v.CommandCreateSceneBinding(value=v.SceneBinding(
                        id=binding,
                        axes=(v.BindingAxis(id=axis, parameter_id=parameter, samples=(
                            v.BindingSample(id=first, value=0), v.BindingSample(id=last, value=1))),),
                        track=track(setup.rotation))),
                    v.CommandSceneKeyform(binding=binding, value=v.SceneKeyformProperty(
                        key=v.PropertyKeyBone(bone=bone, channel=v.BoneChannel.ROTATION),
                        samples=(last,), value=v.ShapeValueScalar(value=30))),
                )
            path = Path(directory) / 'bone.zipzi'
            with session.save(path) as job:
                job.wait()
            with session.open(path) as job:
                job.wait()
            request = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.SCENE_BINDING, id=binding),))
            saved, = session.query(request).records(v.SceneBinding)
            self.assertEqual(saved.track, track(30))
            self.assertEqual(saved.axes[0].id, axis)

    def test_documented_first_local_run_saves_a_reopenable_project(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder).resolve() / 'first.zipzi'
            output = documented_example('first-local', [str(path)])
            self.assertIn('Angle', output)
            self.assertIn(str(path), output)
            with zipzi.local() as runtime:
                session = runtime.sessions.create()
                with session.open(path) as job:
                    job.wait()
                parameter, = session.query(v.QueryCollection(kind=v.ObjectKind.PARAMETER, offset=0, limit=128)).records(v.Parameter)
                self.assertEqual((parameter.name, parameter.minimum, parameter.maximum, parameter.default_value), ('Angle', -30, 30, 0))


class ConnectedLifecycle(Lifecycle,unittest.TestCase):
    factory=staticmethod(connected)

    def test_documented_first_connected_run_selects_without_editing(self):
        with connected() as runtime:
            session = runtime.sessions.create()
            decoy = runtime.sessions.create()
            before = session.info()
            # The fixture owns the explicit endpoint; the documentation script
            # creates its own real client and attaches by the printed session ID.
            arguments = ['--endpoint', str(runtime._backend._endpoint)]
            listing = documented_example('first-connected', arguments)
            self.assertIn(session.id, listing)
            self.assertIn(decoy.id, listing)
            output = documented_example('first-connected', [*arguments, '--session', session.id])
            self.assertIn(session.id, output)
            self.assertIn(before['document_id'], output)
            self.assertEqual(session.info(), before)


class Recovery(unittest.TestCase):
    def test_animation_recovery(self):
        for drop in ('read_blob_binary','release_job','query'):
            with self.subTest(drop=drop),connected(drop, ZIPZI_TEST_DROP_RESPONSE_AFTER='1' if drop=='release_job' else '0', ZIPZI_TEST_JOB_COUNT='1') as runtime:
                s=runtime.sessions.create()
                with s.open(ROOT/'fixtures/function/scalar/smile-v53.zipzi') as job:job.wait()
                model=s.model
                if drop=='query':
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:model.describe()
                    self.assertEqual(len(zipzi.recover_call(lost.exception).motions),3)
                    continue
                pose=model.motions["Blink"].at(range(66))
                with self.assertRaises(zipzi.OutcomeUnknown) as lost:pose.sample()
                self.assertEqual(len(zipzi.recover_call(lost.exception)),66)
                self.assertEqual(len(pose.sample()),66)

    def test_preflight_recovers_typed_report_after_lost_blob_reply(self):
        with connected('read_blob_binary', ZIPZI_TEST_JOB_COUNT='1') as runtime:
            session = runtime.sessions.create()
            source = session.source
            with session.preflight_export(v.ExportFormat.SPINE, source=source) as job:
                with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                    job.wait(timeout=10)
                report = zipzi.recover_call(lost.exception)
                self.assertEqual((report.decision, report.source), ('ready', source))
                self.assertEqual(job.wait(), report)
            self.assertEqual(session.source, source)

    def test_outpaint_recovers_upload_and_publishes_complete_layer(self):
        from zipzi.docs.recipes import outpaint_psd_layer, read_all

        for operation, after in [('query', '1'), ('append_blob_binary', '1'), ('batch', '0'), ('replace_image_blob', '0')]:
            with self.subTest(operation=operation), connected(operation, ZIPZI_TEST_DROP_RESPONSE_AFTER=after) as runtime:
                session = runtime.sessions.create()
                with session.import_project(ROOT / 'crates/zipzi-psd/tests/fixtures/layered.psd', v.ImportFormat.PSD) as job:
                    job.wait()
                row = session.query(v.QueryMeshSummaries(offset=0, limit=1)).value['records'][0]['value']
                asset = row['texture_asset_id']['object_id']
                width, height = (513, 512) if operation == 'append_blob_binary' else (4, 4)
                rgba = bytes([255, 20, 30, 255]) * (width * height - 1) + bytes([10, 40, 80, 255])
                with session.draft('Outpaint') as draft:
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        outpaint_psd_layer(session, draft, row['id'], rgba,
                                           margins=(1, 1, width - 3, height - 3),
                                           settings={'outer_margin': 0})
                    self.assertIsNone(zipzi.recover_call(lost.exception))
                with session.image_blob(asset, source=session.source) as image:
                    self.assertEqual((image.info['width'], image.info['height']), (width, height))
                    self.assertEqual(read_all(image), rgba)
                updated = session.query(v.QueryMeshSummaries(offset=0, limit=1)).value['records'][0]['value']
                self.assertGreater(updated['base_bounds'][2], row['base_bounds'][2])
                session.undo()
                with session.image_blob(asset, source=session.source) as original:
                    self.assertEqual((original.info['width'], original.info['height']), (2, 2))

    def test_clip_sample_recovers_chunked_output_and_releases_its_job(self):
        from zipzi.docs import recipes

        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with connected('read_blob_binary', ZIPZI_TEST_DROP_RESPONSE_AFTER='1',
                       ZIPZI_TEST_JOB_COUNT='1') as runtime, patch('zipzi._kernel._BLOB_CHUNK_BYTES', 128):
            session = runtime.sessions.create()
            clip, bone = scope['keyed_triangle'](session)
            selection = v.BoneSelection(ids=(bone,))
            with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                recipes.sample_clip_frames(session, clip, (0, 7.5), bones=selection)
            recovered = zipzi.recover_call(lost.exception)
            self.assertEqual(recovered, recipes.sample_clip_frames(session, clip, (0, 7.5), bones=selection))
            self.assertEqual(len(recovered['frames']), 2)

    def test_bone_edit_recovers_one_batch_in_the_original_draft(self):
        from zipzi.docs import recipes

        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder).resolve() / 'rig.zipzi'
            with connected() as seed:
                original = seed.sessions.create()
                clip, bone = scope['keyed_triangle'](original)
                with original.save(path) as job:
                    job.wait()
            with connected('batch') as runtime:
                session, _ = recipes.open_or_attach(runtime, path)
                with session.draft() as draft:
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        recipes.edit_bone_bezier(draft, clip, bone, v.BoneChannel.X, start_time=0,
                            handle=v.MotionBezierHandle.CONTROL1, point=v.MotionPoint(time=0.1, value=0.9))
                    self.assertIsNone(zipzi.recover_call(lost.exception))
                    self.assertEqual(draft.source.sequence, 1)
                self.assertEqual(session.info()['history']['undo_steps'], 1)

    def test_clip_render_recovers_publication_receipt(self):
        from zipzi.docs import recipes

        scope = {}
        exec(installed_example('animation.md', 'keyed-triangle'), scope)
        with connected('render_animation', ZIPZI_TEST_JOB_COUNT='1') as runtime, tempfile.TemporaryDirectory() as folder:
            if 'render_frames_v1' not in runtime.capabilities():
                self.skipTest('Host has no GPU rendering')
            session = runtime.sessions.create()
            clip, _ = scope['keyed_triangle'](session)
            source = session.source
            settings = v.RenderSettings(fps=v.RenderRate(num=30, den=1),
                range=v.RenderRangeAuthorFrames(start=0, end=2), size=v.RenderSizePixels(width=32, height=24),
                framing=v.RenderFramingFixedRoi(rect=(-1, -1, 2, 2)))
            path = Path(folder).resolve() / 'frames'
            with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                recipes.render_clip(session, clip, path, settings, v.RenderOutputFrames(), source=source)
            receipt = zipzi.recover_call(lost.exception)
            self.assertTrue(receipt.published)
            self.assertEqual(receipt.plan.source, source)
            self.assertEqual(len(list(path.glob('*.png'))), 2)

    def test_open_or_attach_resumes_the_recipe_after_each_lost_reply(self):
        from zipzi.docs.recipes import open_or_attach

        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'project.zipzi'
            with connected() as seed:
                with seed.sessions.create().save(path) as job:
                    job.wait(timeout=10)
            for operation in ('list_sessions', 'create_session', 'session_info', 'open', 'job', 'release_job'):
                with self.subTest(operation=operation), connected(operation, ZIPZI_TEST_JOB_COUNT='1') as runtime:
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        open_or_attach(runtime, path)
                    session, created = zipzi.recover_call(lost.exception)
                    self.assertTrue(created)
                    self.assertTrue(path.samefile(session.info()['path']))
                    self.assertEqual([row['session'] for row in runtime.sessions.list()], [session.id])
                    with session.save(path) as job:
                        job.wait(timeout=10)
            with connected('attach_session') as runtime:
                owner, _ = open_or_attach(runtime, path)
                owner.detach()
                with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                    open_or_attach(runtime, path)
                attached, created = zipzi.recover_call(lost.exception)
                self.assertFalse(created)
                self.assertEqual(attached.id, owner.id)
                attached.detach()

    def test_open_or_attach_preserves_failure_across_lost_cleanup(self):
        from zipzi.docs.recipes import open_or_attach

        with tempfile.TemporaryDirectory() as directory:
            missing = Path(directory) / 'missing.zipzi'
            for operation in ('open', 'job', 'release_job', 'close_session'):
                with self.subTest(operation=operation), connected(operation) as runtime:
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        open_or_attach(runtime, missing)
                    with self.assertRaises(zipzi.SdkFailure) as failure:
                        zipzi.recover_call(lost.exception)
                    self.assertEqual(failure.exception.code, 'PROJECT_IO')
                    self.assertEqual(runtime.sessions.list(), ())

    def test_open_or_attach_recovers_when_another_open_wins_the_path(self):
        from zipzi.docs.recipes import open_or_attach

        with connected('close_session') as runtime, tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'resident.zipzi'
            owner = runtime.sessions.create()
            with owner.save(path) as job:
                job.wait(timeout=10)
            with owner.draft() as draft:
                draft.apply(create())
                # The first listing predates the winning open. The host rejects
                # the second open and drops the temporary session's close reply.
                with patch.object(runtime.sessions, 'list', side_effect=[(), runtime.sessions.list()]):
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        open_or_attach(runtime, path)
                    session, created = zipzi.recover_call(lost.exception)
                self.assertFalse(created)
                self.assertEqual(session.id, owner.id)
                session.detach()
            self.assertEqual(owner.query(v.QuerySummary()).value['parameters'], 1)
            self.assertEqual([row['session'] for row in runtime.sessions.list()], [owner.id])

    def test_generate_mesh_recovers_geometry_and_releases_its_handles(self):
        alpha = bytes(255 if 4 <= x < 28 and 4 <= y < 28 else 0
                      for y in range(32) for x in range(32))
        for operation in ('editor_mesh_generate_job', 'job', 'read_job_blob',
                          'read_blob_binary', 'release_blob', 'release_job'):
            # Lose the second read so a prefix of the geometry has already arrived.
            after = '1' if operation == 'read_blob_binary' else '0'
            with self.subTest(operation=operation), connected(
                operation, ZIPZI_TEST_JOB_COUNT='1', ZIPZI_TEST_DROP_RESPONSE_AFTER=after
            ) as runtime, patch('zipzi._kernel._BLOB_CHUNK_BYTES', 128):
                with patch.object(runtime._backend, 'request', wraps=runtime._backend.request) as requests:
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        runtime.generate_mesh(32, 32, alpha=alpha)
                    geometry = zipzi.recover_call(lost.exception)
                self.assertIsInstance(geometry, v.MeshGeometry)
                self.assertEqual(geometry, runtime.generate_mesh(32, 32, alpha=alpha))
                releases = [args.args[0]['blob'] for args in requests.call_args_list
                            if args.args[0]['op'] == 'release_blob']
                self.assertEqual(len(releases), 1)
                with self.assertRaises(zipzi.SdkFailure) as released:
                    zipzi.Blob(runtime, releases[0], 0).read(0, 0)
                self.assertEqual(released.exception.code, 'BLOB_NOT_FOUND')

    def test_generate_mesh_preserves_job_failure_across_lost_cleanup(self):
        with connected('release_job', ZIPZI_TEST_JOB_COUNT='1') as runtime:
            with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                runtime.generate_mesh(32, 32, alpha=bytes(1024))
            with self.assertRaises(zipzi.SdkFailure) as failed:
                zipzi.recover_call(lost.exception)
            self.assertEqual(failed.exception.code, 'MESH_EMPTY_FOREGROUND')
            self.assertIsInstance(runtime.generate_mesh(32, 32, alpha=bytes([255]) * 1024), v.MeshGeometry)

    def test_recovered_rejection_retains_authoritative_draft_state(self):
        for oversized in (True, False):
            with self.subTest(oversized=oversized), connected('batch') as runtime:
                session = runtime.sessions.create()
                draft = session.draft()
                command = create(str(uuid4()))
                commands = [command] * (4097 if oversized else 2)
                with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                    draft.apply(*commands)
                with self.assertRaises(zipzi.SdkFailure) as recovered:
                    zipzi.recover_call(lost.exception)
                state = 'ready' if oversized else 'ended'
                self.assertEqual(recovered.exception.details['draft_state'], state)
                self.assertEqual(draft.state, state)
                if oversized:
                    draft.apply(create())
                    draft.publish()
                else:
                    draft.cancel()

    def test_recover_closing_an_unresolved_job_releases_its_slot(self):
        for operation in ('cancel_job', 'job'):
            with self.subTest(operation=operation), connected(operation, ZIPZI_TEST_JOB_COUNT='1') as runtime:
                session = runtime.sessions.create()
                with session.draft() as draft:
                    job = draft.apply_async(create())
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        job.close()
                    self.assertIsNone(zipzi.recover_call(lost.exception))
                    self.assertIsInstance(runtime.generate_mesh(32, 32, alpha=bytes([255]) * 1024), v.MeshGeometry)
                    job.close()

    def test_recovered_job_release_is_idempotent_and_context_safe(self):
        with connected('release_job') as runtime:
            session = runtime.sessions.create()
            with session.draft() as draft:
                with draft.apply_async(create()) as job:
                    job.wait(timeout=5)
                    with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                        job.close()
                    self.assertIsNone(zipzi.recover_call(lost.exception))
                    job.close()
                self.assertEqual(draft.state, 'ready')
            self.assertEqual(session.query(v.QuerySummary()).value['parameters'], 1)

    def test_batch_recovery_updates_one_candidate_sequence_and_publishes_once(self):
        with connected('batch') as runtime:
            session = runtime.sessions.create()
            id = str(uuid4())
            cursor = session.version
            draft = session.draft()
            with self.assertRaises(zipzi.OutcomeUnknown) as lost:
                draft.apply(create(id))
            self.assertEqual(draft.source.sequence, 0)
            zipzi.recover_call(lost.exception)
            self.assertEqual(draft.source.sequence, 1)
            self.assertEqual(draft.query(query(id)).value['records'][0]['value']['name'], 'p')
            draft.publish()
            self.assertEqual(len(session.events(cursor)), 1)
            self.assertEqual(session.info()['history']['undo_steps'], 1)

    def test_event_gap_requires_resubscription(self):
        with connected(ZIPZI_TEST_EVENT_COUNT='1') as runtime:
            session = runtime.sessions.create()
            cursor = session.version
            for _ in range(3):
                with session.draft() as draft:
                    draft.apply(create())
            with self.assertRaises(zipzi.SdkFailure) as error:
                session.events(cursor)
            self.assertEqual(error.exception.code, 'EVENT_GAP')
            self.assertEqual(session.events(v.Version.from_wire(session.subscribe()['cursor'])), ())

    def test_binary_upload_and_read_recovery_keep_original_projection(self):
        for operation in ('append_blob_binary', 'read_blob_binary'):
            with self.subTest(operation=operation), connected(operation) as runtime:
                with runtime.blob(4) as blob:
                    try:
                        end = blob.append(0,b'abcd')
                    except zipzi.OutcomeUnknown as unknown:
                        end = zipzi.recover_call(unknown)
                    self.assertEqual(end,4)
                    blob.seal()
                    try:
                        value = blob.read(1,2)
                    except zipzi.OutcomeUnknown as unknown:
                        value = zipzi.recover_call(unknown)
                    self.assertEqual(value,b'bc')

    def test_lost_publish_response_recovers_once_and_finishes_draft(self):
        with connected(drop='publish') as runtime:
            session=runtime.sessions.create(); draft=session.draft(); draft.apply(create())
            with self.assertRaises(zipzi.OutcomeUnknown) as caught: draft.publish()
            result=zipzi.recover_call(caught.exception)
            self.assertEqual(result['kind'],'commit'); self.assertEqual(draft.state,'ended')
            self.assertEqual(session.info()['history']['undo_steps'],1)

    def test_lost_create_response_preserves_original_projection(self):
        with connected(drop='create_session') as runtime:
            with self.assertRaises(zipzi.OutcomeUnknown) as caught: runtime.sessions.create()
            session=zipzi.recover_call(caught.exception)
            self.assertIsInstance(session,zipzi.Session)
            self.assertEqual(len(runtime.sessions.list()),1)

    def test_lost_close_response_can_be_recovered(self):
        with connected(drop='release_client') as runtime:
            with self.assertRaises(zipzi.OutcomeUnknown) as caught: runtime.close()
            self.assertIsNone(zipzi.recover_call(caught.exception))
            runtime.close()


if __name__=='__main__': unittest.main()
