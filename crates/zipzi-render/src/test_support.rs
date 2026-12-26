//! Shared inputs and error bounds for the native vs wgpu integration tests.
use crate::{
    sources::{SourceTexture, SourceTextures},
    Affine2, ViewportConfig,
};
use std::sync::Arc;
use zipzi_contract::{
    evaluation::{Drawable, DrawableFrame, OffscreenFrame},
    model::Vec2,
};

pub const KEYS: [&str; 3] = ["base", "mask", "front"];
pub const PIXELS: [[u8; 8]; 3] = [
    [255, 70, 30, 180, 40, 80, 240, 255],
    [255, 255, 255, 128, 255, 255, 255, 255],
    [255, 0, 255, 0, 20, 220, 80, 190],
];

pub fn catalog<V>(views: impl IntoIterator<Item = V>, repeat: bool) -> SourceTextures<V> {
    let mut catalog = SourceTextures::new(
        KEYS.into_iter()
            .zip(views)
            .map(|(id, view)| {
                (
                    id.to_owned(),
                    SourceTexture {
                        view,
                        width: 2,
                        height: 1,
                    },
                )
            })
            .collect(),
    );
    for key in KEYS {
        catalog.set_repeat(key, repeat);
        catalog.set_revision(key, 1);
    }
    catalog
}

pub fn assert_rgba_close(actual: &[u8], expected: &[u8], label: &str) {
    assert_eq!(actual.len(), expected.len(), "{label} image size");
    assert!(
        !actual.is_empty() && actual.len().is_multiple_of(4),
        "{label} invalid RGBA buffer"
    );
    let mut max = 0;
    let mut sum = 0u64;
    for (&a, &b) in actual.iter().zip(expected) {
        let delta = a.abs_diff(b);
        max = max.max(delta);
        sum += u64::from(delta);
    }
    let mean = sum as f64 / actual.len() as f64;
    assert!(max <= 3 && mean < 0.4, "{label}: max={max} mean={mean}");
}

pub fn quad(id: &str, texture: &str, rect: [f32; 4]) -> Drawable {
    let [x, y, w, h] = rect;
    Drawable {
        id: id.into(),
        texture_asset_id: texture.into(),
        positions: vec![
            Vec2::new(x, y),
            Vec2::new(x + w, y),
            Vec2::new(x + w, y - h),
            Vec2::new(x, y - h),
        ],
        uvs: Arc::from([
            Vec2::new(0., 1.),
            Vec2::new(1., 1.),
            Vec2::new(1., 0.),
            Vec2::new(0., 0.),
        ]),
        indices: Arc::from([0, 1, 2, 0, 2, 3]),
        ..Default::default()
    }
}

pub fn viewport(extent: [u32; 2], scale: f32, offset: Vec2) -> ViewportConfig {
    ViewportConfig {
        transform: Affine2 {
            a: Vec2::new(scale, 0.),
            b: Vec2::new(0., -scale),
            origin: offset,
        },
        target_extent: Vec2::new(extent[0] as f32, extent[1] as f32),
        mask_scale: scale as f64,
    }
}

fn group(id: &str, parent: Option<&str>, order: i32) -> OffscreenFrame {
    OffscreenFrame {
        renderable: true,
        id: id.into(),
        runtime_id: id.into(),
        owner_part_id: String::new(),
        parent_offscreen_id: parent.map(str::to_owned),
        render_order: order,
        opacity: 0.8,
        enabled: true,
        blend_mode: 0,
        flags: 0,
        masks: vec![],
        multiply_color: [0.7, 0.9, 1., 1.],
        screen_color: [0.1, 0.2, 0.05, 1.],
    }
}

/// Run all 180 mesh cases on one renderer to exercise transitions between modes.
pub fn blend_matrix<E>(
    height: f32,
    order: i32,
    mut compare: impl FnMut(&DrawableFrame, &str) -> Result<(), E>,
) -> Result<DrawableFrame, E> {
    let mut frame = DrawableFrame {
        drawables: vec![
            quad("base", "base", [0., 0., 128., height]),
            quad("mask", "mask", [13., -9., 50., 70.]),
            quad("front", "front", [4., -5., 100., 105.]),
        ],
        ..Default::default()
    };
    frame.drawables[1].visible = false;
    frame.drawables[2].masks = vec!["mask".into()];
    frame.drawables[2].render_order = order;
    frame.drawables[2].multiply_color = [0.8, 0.6, 0.9, 1.];
    frame.drawables[2].screen_color = [0.2, 0.1, 0.3, 1.];
    for inverted in [false, true] {
        frame.drawables[2].inverted_mask = inverted;
        for color in 0..18 {
            for alpha in 0..5 {
                frame.drawables[2].raw_blend_mode = Some(color | (alpha << 8));
                compare(
                    &frame,
                    &format!("blend {color}/{alpha}, inverted={inverted}"),
                )?;
            }
        }
    }
    frame.drawables[2].raw_blend_mode = None;
    Ok(frame)
}

pub const GROUP_MODES: [u32; 10] = [0, 1, 2, 4, 16, 17, 256, 512, 768, 1024];

pub fn nest_front(frame: &mut DrawableFrame, [outer, inner]: [i32; 2]) {
    use zipzi_contract::evaluation::RenderCommand::*;
    frame.render_plan = vec![
        DrawMesh {
            mesh_id: "base".into(),
        },
        DrawMesh {
            mesh_id: "mask".into(),
        },
        BeginOffscreen {
            offscreen_id: "outer".into(),
        },
        BeginOffscreen {
            offscreen_id: "inner".into(),
        },
        DrawMesh {
            mesh_id: "front".into(),
        },
        EndOffscreen {
            offscreen_id: "inner".into(),
        },
        EndOffscreen {
            offscreen_id: "outer".into(),
        },
    ];
    frame.offscreens = vec![
        group("outer", None, outer),
        group("inner", Some("outer"), inner),
    ];
    frame.offscreens[0].masks = vec!["mask".into()];
}

/// Independent coverage inputs large enough to trigger atlas packing.
pub fn mask_workload() -> DrawableFrame {
    let mut frame = DrawableFrame::default();
    for i in 0..40 {
        let x = (i % 8) as f32 * 15.;
        let y = -((i / 8) as f32) * 22.;
        let mut mask = quad(&format!("mask{i}"), "mask", [x, y, 10., 18.]);
        mask.visible = false;
        let mut mesh = quad(&format!("mesh{i}"), "front", [x, y, 13., 20.]);
        mesh.masks = vec![mask.id.clone()];
        mesh.render_order = i;
        frame.drawables.extend([mask, mesh]);
    }
    frame
}

/// Identical geometry and masks for the full and borrowed submission paths.
pub fn playback_mask(
    inverted: bool,
    quad: fn(&str, &str) -> Drawable,
) -> (DrawableFrame, zipzi_eval::model::CompiledModel) {
    use zipzi_contract::evaluation::RenderCommand;
    use zipzi_contract::model::{Mesh, Offscreen, Part};
    use zipzi_eval::model::{ControlInput, DrawingItem, Member, MeshInput, ModelInput};
    let mut source = quad("source", "half");
    source.opacity = 0.;
    source.visible = false;
    let mut d = quad("child", "red");
    d.masks = vec![source.id.clone()];
    d.inverted_mask = inverted;
    let mut full = DrawableFrame {
        drawables: vec![source, d],
        ..Default::default()
    };
    full.render_plan.push(RenderCommand::DrawMesh {
        mesh_id: "source".into(),
    });
    let mut controls = ControlInput::default();
    for (id, parent) in [("outer", ""), ("inner", "outer")] {
        controls.parts.push(Part {
            id: id.into(),
            parent_id: parent.into(),
            ..Default::default()
        });
        controls.offscreens.push(Offscreen {
            id: format!("os_{id}"),
            part_id: id.into(),
            ..Default::default()
        });
        full.offscreens.push(OffscreenFrame {
            id: format!("os_{id}"),
            parent_offscreen_id: (!parent.is_empty()).then(|| format!("os_{parent}")),
            enabled: true,
            opacity: 1.,
            multiply_color: [1.; 4],
            ..Default::default()
        });
        full.render_plan.push(RenderCommand::BeginOffscreen {
            offscreen_id: format!("os_{id}"),
        });
    }
    full.render_plan.push(RenderCommand::DrawMesh {
        mesh_id: "child".into(),
    });
    for id in ["inner", "outer"] {
        full.render_plan.push(RenderCommand::EndOffscreen {
            offscreen_id: format!("os_{id}"),
        });
    }
    let model = ModelInput {
        metadata: Default::default(),
        controls,
        namespace: "pixels".into(),
        rig: Default::default(),
        meshes: full
            .drawables
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let mut mesh = Mesh {
                    id: d.id.clone(),
                    part_id: if i == 1 {
                        "inner".into()
                    } else {
                        String::new()
                    },
                    texture_asset_id: d.texture_asset_id.clone().into(),
                    vertex_ids: vec![0, 1, 2, 3],
                    base_positions: d.positions.clone(),
                    uvs: d.uvs.to_vec(),
                    masks: d.masks.clone(),
                    inverted_mask: d.inverted_mask,
                    ..Default::default()
                };
                mesh.appearance.opacity = d.opacity;
                MeshInput {
                    mesh,
                    indices: d.indices.to_vec(),
                    order: i as i32,
                }
            })
            .collect(),
        textures: vec!["half".into(), "red".into()],
        groups: vec![(0..2)
            .map(|i| DrawingItem {
                member: Member::Mesh(i),
                order: i as i32,
                tie: i,
                alternatives: vec![],
            })
            .collect()],
        motions: vec![],
        registrations: vec![],
    }
    .prepare()
    .unwrap();
    (full, model)
}
