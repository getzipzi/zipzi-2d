use super::common::id;
use zipzi_animation::MotionEditingPreview;
use zipzi_core::{BindingAxis, BindingAxisEditing, MeshBinding, MeshKeyform, Parameter};
use zipzi_editor_core::*;

#[test]
fn mesh_vertex_write_uses_the_snapped_pose_and_preserves_the_selected_key() -> anyhow::Result<()> {
    let (doc, _asset) = crate::support::rectangle_document(false)?;
    let model = doc.skeletal_document();
    let mut mesh = model.mesh(&model.mesh_order()[0]).unwrap().clone();
    let mesh_id = mesh.id.clone();
    let vertex = mesh.vertex_ids[0];
    let shift = 10. - mesh.base_positions[0].x;
    for point in &mut mesh.base_positions {
        point.x += shift;
    }
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    let parameter = id(100);
    crate::support::publish_host(&host, client, session, "Bind Mesh position", |commands| {
        commands.replace_mesh(mesh.clone())?;
        commands.create_parameter(Parameter {
            id: parameter.clone(),
            name: "Shape".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(&parameter, vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| MeshKeyform {
                samples: vec![sample.id.clone()],
                positions: mesh
                    .base_positions
                    .iter()
                    .map(|point| zipzi_core::Vec2::new(point.x + sample.value * 3., point.y))
                    .collect(),
                ..Default::default()
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(101),
            mesh_id: mesh_id.clone(),
            axes: vec![axis],
            keyforms,
        })
    })?;
    editor.sync_runtime()?;
    editor.set_workspace(WorkspaceKind::Animation)?;
    let clip = editor.create_timeline_motion(document)?;
    let channel = TimelineChannelId::MeshDeform(mesh_id.clone());
    let row = TimelineRowId::Channel(channel.clone());
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&channel)
            .unwrap()
            .tracks
            .is_empty()
    );
    editor.update_timeline_view(document, |view| view.filter = TimelineFilter::All)?;
    assert!(editor.timeline_rows().unwrap().iter().any(|r| r.id == row));
    let parameter_key = |value| TimelineCommand::WriteValue {
        channel: TimelineChannelId::Parameter(parameter.clone()),
        track_id: None,
        selected_key: None,
        value,
    };
    editor.execute_timeline(document, parameter_key(0.))?;
    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(document, parameter_key(1.))?;
    editor.seek_timeline(document, 0.51)?;
    let write = |x, key| TimelineCommand::WriteMeshDeform {
        mesh: mesh_id.clone(),
        vertex,
        selected_key: key,
        x: Some(x),
        y: None,
    };
    let token = editor.begin_timeline_edit(document, "Set local X")?;
    editor.update_timeline_edit(document, token, write(15., None))?;
    let candidate = &editor.timeline_edit().unwrap().candidate;
    let track = &candidate.skeletal.as_ref().unwrap().channels.deforms[&mesh_id];
    assert_eq!(track.keys[0].time, 0.5);
    assert_eq!(
        track.keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x,
        2.
    );
    let model = editor.document().unwrap().skeletal_document();
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample_clip(Some(candidate), 0.5)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    assert_eq!(draw.positions[0].x, 15.);
    assert!(model.motion(&clip).unwrap().skeletal.is_none());
    editor.cancel_timeline_edit();
    assert_eq!(editor.mesh_deform_position(&mesh_id, vertex, 0.5)?.x, 13.);

    editor.execute_timeline(document, write(15., None))?;
    let projection = editor.timeline_projection().unwrap();
    let track_id = &projection.channel(&channel).unwrap().tracks[0];
    let reference = projection.tracks[track_id].keys[0].reference.clone();
    editor.seek_timeline(document, 0.75)?;
    editor.execute_timeline(document, write(16., Some(reference.clone())))?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&reference)
            .unwrap()
            .time,
        0.5
    );
    assert_eq!(
        editor.timeline_projection().unwrap().tracks[track_id]
            .keys
            .len(),
        1
    );
    assert_eq!(editor.mesh_deform_position(&mesh_id, vertex, 0.5)?.x, 16.);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(editor.mesh_deform_position(&mesh_id, vertex, 0.5)?.x, 15.);
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(editor.mesh_deform_position(&mesh_id, vertex, 0.5)?.x, 16.);
    editor.execute(EditorCommand::Undo)?;

    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(document, parameter_key(0.))?;
    assert_eq!(editor.mesh_deform_position(&mesh_id, vertex, 0.5)?.x, 12.);
    let other = mesh.vertex_ids[1];
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, other, 0.5)?,
        mesh.base_positions[1]
    );
    let assets = tempfile::tempdir()?;
    let path = assets.path().join("mesh-motion.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let doc = Document::open(&path)?;
    let model = doc.skeletal_document();
    assert_eq!(model.mesh(&mesh_id), Some(&mesh));
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample(Some(&clip), 0.5)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    assert_eq!(draw.positions[0].x, 12.);
    Ok(())
}
