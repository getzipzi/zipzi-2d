//! Create a two-image loop on an independent mesh and verify its resolved texture.
use std::sync::Arc;
use zipzi_animation::MotionEditingPreview;
use zipzi_core::{state::DocumentState, Vec2};
use zipzi_sdk::{
    AuthoringSession, MeshCreateSpec, MeshGeometry, MeshSequenceEdit, MeshSequenceFrame,
    MotionContainer, MotionCurveEdit, MotionEdit, ResourceStore, SequenceKey, SequenceMode,
    Snapshot, Status,
};

fn main() -> Result<(), Status> {
    let id = || uuid::Uuid::new_v4().to_string();
    let document = DocumentState::new(&id(), Default::default())?;
    let store = ResourceStore::default();
    let mut session = AuthoringSession::new(Snapshot::new(document, Default::default())?);
    let images = [id(), id()];
    let motion = id();
    let (mesh, _) = session.edit("Flash", |commands| {
        for (asset, color) in images.iter().zip([[255, 0, 0, 255], [0, 0, 255, 255]]) {
            commands.create_empty_asset(asset.clone(), asset.clone())?;
            commands.replace_image(asset, store.prepare_rgba(1, 1, Arc::from(color))?)?;
        }
        let xy = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
        let mesh = commands.create_mesh_spec(MeshCreateSpec {
            id: None,
            name: "Triangle".into(),
            texture_asset_id: images[0].clone(),
            geometry: MeshGeometry {
                vertex_ids: vec![1, 2, 3],
                positions: xy,
                uvs: vec![Vec2::new(0., 1.), Vec2::new(1., 1.), Vec2::new(0., 0.)],
                triangles: vec![[1, 2, 3]],
                meshing: None,
            },
        })?;
        commands.edit_mesh_sequence(
            &mesh,
            MeshSequenceEdit {
                frames: images
                    .iter()
                    .map(|asset| MeshSequenceFrame::Image {
                        asset: asset.clone(),
                        uvs: None,
                        positions: None,
                    })
                    .collect(),
                setup: Some(0),
                redirects: vec![],
            },
        )?;
        commands.edit_motion(MotionEdit::Create {
            id: motion.clone(),
            name: "Flash".into(),
            registration_id: id(),
            destination: MotionContainer::Root,
        })?;
        commands.edit_motion_curve(
            &motion,
            MotionCurveEdit::WriteSequenceKey {
                mesh: mesh.clone(),
                track_id: None,
                key: SequenceKey {
                    id: String::new(),
                    time: 0.,
                    mode: SequenceMode::Loop,
                    index: 0,
                    delay: 1. / 12.,
                },
            },
        )?;
        Ok(mesh)
    })?;

    let mut preview = MotionEditingPreview::for_clip(session.snapshot().document(), &motion, None)?;
    for step in 0..4 {
        let seconds = step as f32 / 12.;
        preview.sample_elapsed(&motion, seconds).unwrap();
        let (frame, pose) = preview.evaluate_drawables_with_pose().unwrap();
        assert_eq!(pose.sequences[&mesh], step % 2);
        assert_eq!(frame.drawables[0].texture_asset_id, images[step % 2]);
        println!("{seconds:.3} s  image {}", pose.sequences[&mesh]);
    }
    Ok(())
}
