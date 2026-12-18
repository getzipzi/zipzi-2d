"""Static ownership and generated-value checks; not executed."""
from pathlib import Path
from typing import assert_type
import zipzi
from zipzi import values as v
from zipzi.values.parameters import Parameter
from zipzi.values.meshes import MeshGeometry
from zipzi.values.rig import Bone

def workflow(runtime: zipzi.Runtime) -> None:
    session = runtime.sessions.create()
    assert_type(session, zipzi.Session)
    assert_type(session.version, v.Version)
    with session.draft() as draft:
        command = v.CommandCreateParameter(spec=v.ParameterCreateSpec(name='p',minimum=0,maximum=1,default_value=0))
        job = draft.apply_async(command)
        assert_type(job, zipzi.Job[v.DraftSource])
        assert_type(job.wait(), v.DraftSource)
        assert_type(draft.query(v.QuerySummary()), zipzi.Snapshot[zipzi.results.Summary])
        assert_type(draft.query(v.QueryParameterRuntimeId(runtime_id='value')).value, None)
        assert_type(draft.query(v.QueryMetadata()), zipzi.Snapshot[zipzi.results.Metadata])
        page = draft.query(v.QueryCollection(kind=v.ObjectKind.PARAMETER, offset=0, limit=2))
        assert_type(page.value['next_offset'], int | None)
        assert_type(page.records(v.Parameter), tuple[v.Parameter, ...])
        assert_type(page.records(v.parameters.Parameter), tuple[Parameter, ...])
        assert_type(v.MeshGeometry, type[MeshGeometry])
        assert_type(v.Bone, type[Bone])
        assert_type(v.scene.Bone, type[Bone])
        assert_type(v.scene.WeightedVertex, type[v.meshes.WeightedVertex])
        job.close()
    assert_type(session.save(Path('/tmp/test.zipzi')).wait()['published'], bool)
    assert_type(session.info()['dirty'], bool)
    assert_type(session.info()['document_version'], int | None)
    assert_type(session.info()['save_document_version'], int)
    assert_type(session.info()['upgrade_pending'], bool)
    assert_type(session.save().wait()['document_version'], int)
    assert_type(session.query(v.QuerySummary()).value['parameters'], int)
    assert_type(session.query(v.QueryParameterRuntimeId(runtime_id='value')).value, None)
    assert_type(session.query(v.QueryMetadata()), zipzi.Snapshot[zipzi.results.Metadata])


def animation(session: zipzi.Session) -> None:
    from zipzi import animation as a

    model = session.model
    assert_type(model, a.Model)
    head = model.bones['Head']
    assert_type(head, a.Bone)
    motion = model.motions['Blink']
    assert_type(motion.tracks.by_id('id').keys.at_frame(0), a.Key)
    assert_type(motion.calls.by_path(('eye',)).clock.keys.at_frame(0), a.ClockKey)
    assert_type(motion.at(1).sample(bones=[head]), tuple[a.Frame, ...])
    assert_type(motion.at(1).only().explain(head), tuple[a.Trace, ...])
    edit = model.edit()
    shot = edit.motion('Test', fps=30, end_frame=90)
    assert_type(shot.parameter(model.parameters['X'], {0: 1}), a.TrackRef)
    mesh = model.meshes['Eye']
    edit.sequence(mesh, images=['red', 'blue'], setup=0)
    assert_type(shot.sequence(mesh, {0: a.hold(0), 6: a.loop(fps=12)}), a.TrackRef)
    key = motion.tracks.by_id('eye').keys.at_frame(0)
    assert_type(key.sequence, v.SequenceKey)
    assert_type(edit.set_sequence_key(key, index=1), None)
    assert_type(motion.presets.for_sequence(mesh), a.Application)
    assert_type(edit.drive_sequence(motion, mesh, at='blink', parameter=model.parameters['X'],
                                    frames={0: 0, 1: 6}), a.ApplicationRef)
