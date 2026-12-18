//! One-shot fixture recorder. Never update the oracle during regression tests.
use super::*;
use std::io::Write;
use zipzi_core::{
    state::{AssetContent, AssetRecord},
    BindingAxis, BindingAxisEditing, Canvas, Mesh, MeshBinding, MeshKeyform, Parameter, Part, Vec2,
};
use zipzi_project::{import_physics3, ResourceStore, ResourceView};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn hair() -> (DocumentState, ResourceView) {
    let mut pixels = Vec::new();
    let ramp = [
        [12, 27, 68],
        [33, 77, 144],
        [49, 146, 186],
        [124, 243, 224],
        [40, 163, 194],
        [24, 85, 133],
        [33, 126, 173],
        [17, 44, 94],
    ];
    for row in 0..64 {
        for rgb in ramp {
            for c in rgb {
                pixels.push((c as f32 * (1. - (row as f32 - 22.).abs() / 120.)) as u8);
            }
            pixels.push(255);
        }
    }
    let image = ResourceStore::default()
        .prepare_rgba(8, 64, pixels.into())
        .unwrap();
    let mut b = cache::combined_cache_document().builder();
    b.set_setup(Canvas::new(100., 100., Vec2::new(50., 50.), 10.).into())
        .unwrap();
    b.create_asset(AssetRecord {
        id: id(1),
        name: "Lagoon".into(),
        content: AssetContent::Image {
            resource: image.key(),
            width: 8,
            height: 64,
        },
    })
    .unwrap();
    let mut mesh = Mesh {
        id: id(2),
        runtime_id: "HairTip".into(),
        name: "发梢".into(),
        texture_asset_id: id(1).into(),
        ..Default::default()
    };
    for i in 0..=24 {
        let t = i as f32 / 24.;
        let x = -0.35 + 0.95 * (t * 6.).sin();
        let width = 0.025 + 1.4 * (1. - t * t);
        let v = 2 * i + 1;
        for side in [0., 1.] {
            mesh.vertex_ids.push(v + side as u32);
            mesh.uvs.push(Vec2::new(side, t));
            mesh.base_positions
                .push(Vec2::new(x + (side - 0.5) * width, 4. - 8. * t));
        }
        if i != 0 {
            mesh.triangles
                .extend([[v - 2, v, v - 1], [v - 1, v, v + 1]]);
        }
    }
    let axis = BindingAxis::new(
        Y,
        vec![
            -1., -0.03, -0.01, -0.006, -0.005, -0.004, -0.003, -0.001, 0., 0.001, 0.003, 0.006,
            0.01, 0.03, 1.,
        ],
    );
    let keyforms = axis
        .samples
        .iter()
        .map(|s| {
            let bend = 2. * (s.value * 150.).atan();
            MeshKeyform {
                samples: vec![s.id.clone()],
                positions: mesh
                    .base_positions
                    .iter()
                    .zip(&mesh.uvs)
                    .map(|(v, uv)| {
                        Vec2::new(
                            v.x + bend * uv.y.powi(2),
                            v.y + 0.08 * bend.powi(2) * uv.y.powi(3),
                        )
                    })
                    .collect(),
                ..Default::default()
            }
        })
        .collect();
    b.create_mesh(mesh).unwrap();
    b.create_binding(MeshBinding {
        id: id(3),
        mesh_id: id(2),
        axes: vec![axis],
        keyforms,
    })
    .unwrap();
    (
        b.freeze().unwrap().state,
        ResourceView::default().with_images([image]),
    )
}

fn joy() -> (DocumentState, ResourceView) {
    let loaded = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function/controls/joy-v53.zipzi"
    ))
    .unwrap();
    let doc = prepare(&loaded.document, |b| {
        b.create_parameter(Parameter {
            id: Y.into(),
            runtime_id: "ParamY".into(),
            name: "Y".into(),
            minimum: -1.,
            maximum: 1.,
            ..Default::default()
        })
    });
    let doc = import_physics3(
        &doc,
        &id(4),
        &cache::THIRTY_PHYSICS3.replace("ParamX", "EyeOpen"),
    )
    .unwrap()
    .candidate;
    (doc, loaded.resources)
}

fn slider() -> (DocumentState, ResourceView) {
    let mut b = DocumentState::new(id(5), Default::default())
        .unwrap()
        .builder();
    b.create_part(Part {
        id: id(6),
        runtime_id: "Actor".into(),
        ..Default::default()
    })
    .unwrap();
    zipzi_spine::import_animation(
        &mut b,
        id(6).into(),
        include_str!("../../../../fixtures/function/playback/slider.json"),
        &Default::default(),
    )
    .unwrap();
    (b.freeze().unwrap().state, Default::default())
}

#[test]
#[ignore = "generate independent recordings only in a new directory"]
fn record_function_fixtures() {
    let dir = std::path::PathBuf::from(std::env::var_os("ZIPZI_RECORD_FUNCTION").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, (doc, resources)) in [("hair", hair()), ("joy", joy()), ("slider", slider())] {
        let bytes = native_bytes_with_resources(&doc, &resources);
        let loaded = load_native_with_resources(&bytes).unwrap();
        std::fs::write(
            dir.join(format!("{name}-v{}.zipzi", loaded.document_version)),
            bytes,
        )
        .unwrap();
        for (case, rows) in scenarios(name, &loaded.document) {
            let mut out = std::fs::File::create_new(dir.join(format!("{case}.jsonl"))).unwrap();
            for row in rows {
                writeln!(out, "{row}").unwrap();
            }
        }
    }
}
