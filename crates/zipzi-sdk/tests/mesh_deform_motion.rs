use super::{id, image, session};
use zipzi_animation::{skeletal::SkeletalClip, MotionEditingPreview, MotionPreview};
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::{
    BindingAxis, BindingAxisEditing, DrawableFrame, FrameEvaluator, MeshBinding, MeshKeyform,
    Parameter, RotationPose, RotationTransform, Transform, TransformData, Vec2,
};
use zipzi_sdk::{
    AuthoringSession, Commands, MotionCurveEdit, MotionKeyRef, ProjectIo, ResourceStore, Status,
};

fn edit(
    session: &mut AuthoringSession,
    write: impl FnOnce(&mut Commands<'_>) -> Result<(), Status>,
) {
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), write).unwrap();
    session
        .publish(draft.prepare("Edit Mesh motion").unwrap())
        .unwrap();
}

fn vertex(frame: &DrawableFrame, index: usize) -> Vec2 {
    frame
        .drawables
        .iter()
        .find(|drawable| drawable.id == id(3))
        .unwrap()
        .positions[index]
}

#[test]
fn mesh_deform_keys_follow_vertex_ids_and_compose_before_the_parent() {
    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let mut mesh = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    for point in &mut mesh.base_positions {
        point.x += 10.;
    }
    let write = |vertex_id, time, offset, key| MotionCurveEdit::WriteMeshDeformKey {
        mesh: id(3),
        vertex_id,
        time,
        offset,
        track_id: id(20),
        key_id: id(key),
    };
    edit(&mut session, |commands| {
        commands.replace_mesh(mesh.clone())?;
        commands.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        for key in [
            write(1, 0.5, Vec2::new(2., 0.), 21),
            write(1, 1., Vec2::new(6., 0.), 22),
            write(2, 0.5, Vec2::new(0., 1.), 23),
        ] {
            commands.edit_motion_curve(&id(10), key)?;
        }
        Ok(())
    });
    let first = session.snapshot().document().clone();
    assert!(first.rig().is_none() && first.parameter_order().is_empty());
    let track = &first
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&id(3)];
    assert_eq!(track.id, id(20));
    assert_eq!(track.keys.len(), 2);
    assert_eq!(track.keys[0].id, id(21));
    let mut editing = MotionEditingPreview::new(&first);
    let mut playback = MotionPreview::new(&first);
    playback.schedule_motion(&id(10), 0.5).unwrap();
    for (time, expected) in [(0.25, 10.), (0.5, 12.), (0.75, 14.), (1., 16.), (0.25, 10.)] {
        editing.sample(Some(&id(10)), time).unwrap();
        playback.seek(0.5 + time).unwrap();
        let frame = editing.evaluate_drawables().unwrap();
        assert_eq!(vertex(&frame, 0).x, expected);
        assert_eq!(
            vertex(&playback.evaluate_drawables().unwrap(), 0),
            vertex(&frame, 0)
        );
    }

    let mut invalid = mesh.clone();
    invalid.vertex_ids[0] = 4;
    invalid.triangles = vec![[4, 2, 3]];
    let mut draft = session.begin_draft();
    assert_eq!(
        draft
            .batch(draft.source(), |commands| commands.replace_mesh(invalid))
            .unwrap_err()
            .code,
        "MISSING_DEFORM_VERTEX"
    );
    assert_eq!(
        session.snapshot().document().content_id(),
        first.content_id()
    );

    mesh.vertex_ids.rotate_left(1);
    mesh.base_positions.rotate_left(1);
    mesh.uvs.rotate_left(1);
    mesh.deformer_id = id(30);
    edit(&mut session, |commands| {
        crate::support::insert_transform(
            commands,
            Transform {
                id: id(30),
                name: "Parent".into(),
                part_id: Some(id(2).into()),
                data: TransformData::Rotation(RotationTransform {
                    base_angle: 0.,
                    pose: RotationPose {
                        scale: 2.,
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        )?;
        commands.replace_mesh(mesh.clone())?;
        commands.create_parameter(Parameter {
            id: id(31),
            name: "Shape".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(id(31), vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| MeshKeyform {
                samples: vec![sample.id.clone()],
                positions: mesh
                    .base_positions
                    .iter()
                    .map(|p| Vec2::new(p.x + 3. * sample.value, p.y))
                    .collect(),
                ..Default::default()
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            keyforms,
        })
    });
    let directory = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(directory.path().join("cache"), resources);
    let path = directory.path().join("mesh-deform.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let reopened = loaded.document;
    let track = &reopened
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&id(3)];
    assert_eq!(
        track,
        &first
            .motion(&id(10))
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .deforms[&id(3)]
    );
    let clip = SkeletalClip::bind_motion(&reopened, &id(10)).unwrap();
    let mut frame = DrawableFrame::default();
    let mut evaluator = FrameEvaluator::default();
    for (parameter, x) in [(1., 30.), (0., 24.)] {
        clip.evaluate(
            0.5,
            None,
            &[(id(31), parameter)].into(),
            &mut evaluator,
            &mut frame,
        )
        .unwrap();
        assert_eq!(vertex(&frame, 2), Vec2::new(x, 0.));
        assert_eq!(vertex(&frame, 0), Vec2::new(22. + 6. * parameter, 2.));
    }

    edit(&mut session, |commands| {
        commands.edit_motion_curve(
            &id(10),
            MotionCurveEdit::DeleteKeys(
                [21, 22]
                    .into_iter()
                    .map(|key| MotionKeyRef {
                        track_id: id(20),
                        key_id: id(key),
                    })
                    .collect(),
            ),
        )
    });
    assert!(session
        .snapshot()
        .document()
        .motion(&id(10))
        .unwrap()
        .skeletal
        .is_none());
}
