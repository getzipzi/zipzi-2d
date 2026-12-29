//! Shared pixel expectations for the native Metal and Windows overlay shaders.
use std::sync::Arc;
use zipzi_editor_core::{OverlaySnapshot, OverlayVertex, OverlayVertexKind as K, ViewportPoint};
use zipzi_editor_render::{OverlayViewport, canvas_overlay::*};

fn p(x: f32, y: f32) -> ViewportPoint {
    ViewportPoint { x, y }
}
pub(super) fn pixel(bytes: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    bytes[((y * width + x) * 4) as usize..][..4]
        .try_into()
        .unwrap()
}
pub(super) fn expected(c: Color) -> [u8; 4] {
    [
        (c[2] * c[3] * 255.).round() as u8,
        (c[1] * c[3] * 255.).round() as u8,
        (c[0] * c[3] * 255.).round() as u8,
        (c[3] * 255.).round() as u8,
    ]
}

#[test]
fn shear_arcs_stay_clear_of_the_ring_and_highlight_only_the_active_axis() -> anyhow::Result<()> {
    use zipzi_editor_core::{BoneShearHandles, BoneTransformRing, CanvasGestureKind};
    let mut render = super::bone_renderer()?;
    let mut overlay = OverlaySnapshot::default();
    overlay.bone_shear_handles = Some(BoneShearHandles {
        origin: p(56., 56.),
        x: p(26., 56.),
        y: p(56., 26.),
    });
    overlay.bone_ring = Some(BoneTransformRing {
        origin: p(56., 56.),
        direction: [1., 0.],
        radius: 22.,
    });
    let mut cache = CanvasOverlayCache::default();
    let palette = CanvasPalette::new(false);
    let mut draw = |overlay: &OverlaySnapshot| {
        let list = cache.prepare(overlay, [80.; 2], palette, CanvasOptions::default())?;
        render(
            OverlayViewport {
                extent: [160; 2],
                scale: 2.,
                origin: [0.; 2],
            },
            list,
        )
    };
    let idle = draw(&overlay)?;
    for (x, y) in [(52, 112), (112, 52)] {
        assert_eq!(pixel(&idle, 160, x, y), expected(palette.bone_handle));
    }
    for (x, y) in [(60, 112), (112, 60), (72, 72)] {
        assert_eq!(pixel(&idle, 160, x, y), [0; 4]);
    }
    overlay.bone_ring = None;
    overlay.feedback.bone_handle_restrictions.shear_y = Some("Constrained".into());
    let restricted = draw(&overlay)?;
    assert_eq!(
        pixel(&restricted, 160, 112, 52),
        expected(palette.restricted)
    );
    assert_eq!(
        pixel(&restricted, 160, 52, 112),
        expected(palette.bone_handle)
    );
    assert!((1..32).contains(&pixel(&restricted, 160, 72, 72)[3]));
    overlay.feedback.bone_handle_hint = Some(CanvasGestureKind::BoneShearX);
    let hot = draw(&overlay)?;
    // The active arc grows along the tangent, preserving the grip center.
    assert_eq!(pixel(&restricted, 160, 54, 127), [0; 4]);
    assert_eq!(pixel(&hot, 160, 54, 127), expected(palette.bone_handle));
    assert_eq!(pixel(&hot, 160, 112, 52), expected(palette.restricted));
    Ok(())
}

#[test]
fn weight_selection_rings_preserve_pies_and_cover_unselected_neighbors() -> anyhow::Result<()> {
    use zipzi_editor_core::WeightPie;

    let mut render = super::bone_renderer()?;
    let pie = |x, selected| WeightPie {
        position: p(x, 16.),
        selected,
        slices: vec![(if selected { 0x05bfff } else { 0xff0000 }, 1.)],
    };
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            editing_bone_weights: true,
            weight_pies: vec![
                pie(16., true),
                pie(44., true),
                // A later unselected vertex overlaps the second white rim.
                pie(53., false),
            ],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &snapshot,
        [64., 32.],
        CanvasPalette::new(true),
        CanvasOptions::default(),
    )?;
    let bytes = render(
        OverlayViewport {
            extent: [256, 128],
            scale: 4.,
            origin: [0.; 2],
        },
        Arc::new(list),
    )?;
    let sample = |x: f32| pixel(&bytes, 256, (x * 4.) as u32, 64);
    let ink = [33, 23, 18, 255];
    for center in [16., 44.] {
        assert_eq!(sample(center + 4.5), [255, 191, 5, 255]);
        assert_eq!(sample(center + 5.5), ink);
        assert_eq!(sample(center + 7.), [255; 4]);
        assert_eq!(sample(center + 8.5), ink);
        assert_eq!(sample(center - 9.75), [0; 4]);
    }
    Ok(())
}

#[test]
fn ik_reticle_has_a_translucent_center_and_four_red_ticks() -> anyhow::Result<()> {
    use zipzi_editor_core::{OverlayBone, canvas_style::BoneScreenSize};

    let mut render = super::bone_renderer()?;
    let center = p(48.5, 48.5);
    let zoom = 6.;
    let unit = BoneScreenSize::for_pose("ik", 1., zoom, 0., 1.).glyph_scale;
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![OverlayBone {
                display_color: None,
                origin: center,
                tip: center,
                icon: "ik".into(),
                icon_angle: 0.,
                icon_size: 1.,
                scale_y: 1.,
                zoom,
                icon_order: 0,
                constrained: false,
                foreground: true,
                color: Some(0xff00_00ff),
                selected: false,
                hovered: false,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &snapshot,
        [96.; 2],
        CanvasPalette::new(true),
        CanvasOptions::default(),
    )?;
    let bytes = render(
        OverlayViewport {
            extent: [96; 2],
            scale: 1.,
            origin: [0.; 2],
        },
        Arc::new(list),
    )?;
    let sample = |x: f32, y: f32| {
        pixel(
            &bytes,
            96,
            (center.x + unit * x) as u32,
            (center.y + unit * y) as u32,
        )
    };
    let face = sample(0., 0.);
    let [b, g, r, a] = face;
    assert_eq!([b, g, r], [0, 0, a]);
    assert!((100..=130).contains(&a));
    let red = [0, 0, 255, 255];
    for (x, y) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
        assert_eq!(sample(x * 3., y * 3.), face);
        assert_eq!(sample(x * 4., y * 4.), red);
        assert_eq!(sample(x * 7.75, y * 7.75), red);
        assert_eq!(sample(x * 8.5, y * 8.5), [0; 4]);
        assert_eq!(sample(x * 4.5 - y * 1.6, y * 4.5 + x * 1.6), face);
    }
    assert_eq!(sample(3.65, 3.65), face);
    assert_eq!(sample(4.5, 4.5), red);
    assert_eq!(sample(5.5, 5.5), [0; 4]);
    // On a transparent surface, pure red has the same premultiplied red and alpha.
    // A black outline would increase alpha at the inner rim or alongside the ticks.
    let mut outer_outline = false;
    for (i, pixel) in bytes.chunks_exact(4).enumerate() {
        let dx = (i % 96) as f32 + 0.5 - center.x;
        let dy = (i / 96) as f32 + 0.5 - center.y;
        let radius = dx.hypot(dy) / unit;
        if radius < 6.4 {
            assert!(
                pixel[3].abs_diff(pixel[2]) <= 1,
                "inner outline at ({dx}, {dy})"
            );
            assert!(
                pixel[3] >= face[3].saturating_sub(1),
                "gap in dial face at ({dx}, {dy})"
            );
        } else if radius >= 7. && pixel[3].saturating_sub(pixel[2]) > 16 {
            outer_outline = true;
        }
    }
    assert!(outer_outline, "missing exterior outline");
    Ok(())
}

#[test]
fn parent_link_arrow_paints_over_the_control_at_the_parent_end() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bone_parent_links: vec![(p(60., 20.5), p(20., 20.5))],
            vertices: vec![OverlayVertex {
                id: 0,
                kind: K::Mesh,
                position: p(24., 20.5),
                selected: true,
                hovered: false,
                editable: true,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let palette = CanvasPalette {
        mesh_selected: [0., 0., 1., 1.],
        ..CanvasPalette::new(false)
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [64., 40.],
        palette,
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [64 * scale, 40 * scale];
        let bytes = render(
            OverlayViewport {
                extent,
                scale: scale as f32,
                origin: [0.; 2],
            },
            list.clone(),
        )?;
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        let [b, g, r, a] = sample(58, 20);
        assert!(
            r > 200 && b < 65 && g < 65 && a > 220,
            "missing child-end dash at {scale}x"
        );
        assert_eq!(sample(55, 20), [0; 4], "gap between dashes");
        // Off the line center, only the filled arrowhead can cover the blue marker.
        let [b, g, r, a] = sample(24, 21);
        assert!(
            r > 200 && g < 65 && b < 90 && a == 255,
            "parent arrow over marker at {scale}x: {r},{g},{b},{a}"
        );
    }
    Ok(())
}

#[test]
fn active_weight_bone_matches_normal_bone_hover() -> anyhow::Result<()> {
    let pivot = p(18.5, 24.5);
    let draw = |icon: &str, editing_bone_weights, selected, hovered| {
        CanvasDrawList::new(
            &OverlaySnapshot {
                geometry: zipzi_editor_core::OverlayGeometry {
                    editing_bone_weights,
                    bones: vec![zipzi_editor_core::OverlayBone {
                        display_color: None,
                        origin: pivot,
                        tip: p(76.5, 24.5),
                        icon: icon.into(),
                        icon_angle: 0.,
                        icon_size: 1.,
                        scale_y: 1.,
                        icon_order: 0,
                        constrained: false,
                        zoom: 1.,
                        foreground: !icon.is_empty(),
                        color: Some(0xff8324cc),
                        selected,
                        hovered,
                    }],
                    weight_triangles: vec![[
                        (p(0., 0.), 0x536bffe0),
                        (p(88., 0.), 0xff8324e0),
                        (p(0., 64.), 0x00d4abe0),
                    ]],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            },
            [88., 48.],
            CanvasPalette::new(false),
            CanvasOptions::default(),
        )
    };
    for icon in ["", "star", "circle"] {
        let idle = draw(icon, false, false, false)?;
        let hover = draw(icon, false, false, true)?;
        assert_ne!(idle, hover);
        assert_eq!(draw(icon, true, false, false)?, idle);
        for (selected, hovered) in [(true, false), (false, true), (true, true)] {
            assert_eq!(draw(icon, true, selected, hovered)?, hover);
        }
    }
    Ok(())
}

#[test]
fn selected_pivot_and_rotation_grip_keep_their_colors_at_fractional_dpi() -> anyhow::Result<()> {
    use zipzi_editor_core::{BoneTransformRing, OverlayBone};

    let mut render = super::bone_renderer()?;
    let center = p(20.5, 30.5);
    let mut overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![OverlayBone {
                display_color: None,
                origin: center,
                tip: p(85.5, center.y),
                selected: true,
                hovered: false,
                constrained: false,
                foreground: false,
                color: Some(0xffffffff),
                icon: "circle".into(),
                icon_order: 0,
                icon_angle: 0.,
                icon_size: 1.,
                scale_y: 1.,
                zoom: 2.,
            }],
            vertices: vec![OverlayVertex {
                id: 0,
                kind: K::Mesh,
                position: center,
                selected: true,
                hovered: false,
                editable: true,
            }],
            bone_ring: Some(BoneTransformRing {
                origin: center,
                direction: [1., 0.],
                radius: 18.,
            }),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let palette = CanvasPalette::new(true);
    let red = expected([1., 0., 0., 1.]);
    let disabled = expected(palette.restricted);
    for (translation_locked, rotation_locked) in [(false, true), (true, false)] {
        overlay.feedback.bone_handle_restrictions.translate =
            translation_locked.then(|| "Locked".into());
        overlay.feedback.bone_handle_restrictions.rotate = rotation_locked.then(|| "Locked".into());
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [100., 64.],
            palette,
            CanvasOptions::default(),
        )?);
        for scale in [1.25, 1.5, 1.75] {
            let viewport = OverlayViewport {
                extent: [(100. * scale) as u32 + 1, (64. * scale) as u32 + 1],
                scale,
                origin: [-3.25, 7.375],
            };
            let bytes = render(viewport, list.clone())?;
            let sample = |x, y| {
                let physical = |p: f32, o: f32| ((p + o) * scale - (o * scale).floor()) as u32;
                pixel(
                    &bytes,
                    viewport.extent[0],
                    physical(x, viewport.origin[0]),
                    physical(y, viewport.origin[1]),
                )
            };
            assert_eq!(
                sample(center.x, center.y),
                if translation_locked { disabled } else { red },
                "selected pivot at {scale}x"
            );
            assert_eq!(
                sample(center.x + 18., center.y),
                if rotation_locked { disabled } else { red },
                "rotation grip at {scale}x"
            );
        }
    }
    Ok(())
}

#[test]
fn skeletal_shaft_retains_fill_and_outline_at_a_subpixel_tip() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![zipzi_editor_core::OverlayBone {
                display_color: None,
                origin: p(10., 20.5),
                tip: p(90., 20.5),
                icon_angle: 0.,
                icon_size: 1.,
                scale_y: 1.,
                icon_order: 0,
                constrained: false,
                zoom: 1.,
                foreground: false,
                icon: String::new(),
                color: Some(0xffdd42ff),
                selected: false,
                hovered: false,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &snapshot,
        [100., 42.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1u32, 2] {
        let extent = [100 * scale, 42 * scale];
        let bytes = render(
            OverlayViewport {
                extent,
                scale: scale as f32,
                origin: [0.; 2],
            },
            list.clone(),
        )?;
        let sample = |x| pixel(&bytes, extent[0], x * scale, (20.5 * scale as f32) as u32);
        let body = sample(30);
        assert_eq!(body[..2], [59, 199]);
        assert!((229..=230).contains(&body[2]));
        assert!((body[2]..=235).contains(&body[3]));
        // Red measures fill coverage. Both sides have the same outline.
        let mut max_outline = 0;
        for y in (14 * scale)..(29 * scale) {
            let [b, g, r, a] = pixel(&bytes, extent[0], 22 * scale, y);
            let mirror = 41 * scale - 1 - y;
            let other = pixel(&bytes, extent[0], 22 * scale, mirror);
            assert!(a.abs_diff(other[3]) <= 1);
            max_outline = max_outline.max(a - r);
            for (channel, authored) in [(b, 0x42_u16), (g, 0xdd)] {
                let expected = (authored * u16::from(r) + 127) / 255;
                assert!(u16::from(channel).abs_diff(expected) <= 2);
            }
        }
        assert!(max_outline > 10, "missing shaft outline at {scale}x");
        let tip = sample(88);
        assert!(
            tip[2] > 0 && tip[2] < 180,
            "tip fill coverage at {scale}x: {tip:?}"
        );
        assert!(
            tip[3].saturating_sub(tip[2]) > 12,
            "missing tip outline at {scale}x: {tip:?}"
        );
        let cap = sample(90);
        assert_eq!(cap[..3], [0; 3]);
        assert!(cap[3] > 10, "missing tip cap at {scale}x: {cap:?}");
        assert_eq!(sample(91), [0; 4]);
    }
    Ok(())
}

#[test]
fn shaft_reaches_its_own_pivot_when_another_pivot_overlaps_the_origin() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let selected = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(40.5, 68.5),
        tip: p(150.5, 93.5),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 10.45,
        foreground: false,
        icon: String::new(),
        color: Some(0xff3f00ff),
        selected: true,
        hovered: false,
    };
    let neighbor = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(48.5, 46.5),
        tip: p(10.5, -2400.5),
        selected: false,
        ..selected.clone()
    };
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![neighbor, selected],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &snapshot,
        [160., 110.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [160 * scale, 110 * scale];
        let bytes = render(
            OverlayViewport {
                extent,
                scale: scale as f32,
                origin: [0.; 2],
            },
            list.clone(),
        )?;
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        assert_eq!(sample(62, 73), [255, 237, 0, 255]);
        assert!(sample(40, 68)[0] < 100, "shaft inside its own pivot");
    }
    Ok(())
}

#[test]
fn translucent_joints_exclude_both_shaft_ends_and_glyph_notches_point_right() -> anyhow::Result<()>
{
    let mut render = super::bone_renderer()?;
    let parent = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(15., 25.),
        tip: p(74., 25.),
        zoom: 3.,
        icon_size: 2.,
        foreground: false,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        icon_angle: 0.,
        icon: String::new(),
        color: Some(0xff404080),
        selected: false,
        hovered: false,
    };
    // Child is slightly offset from the tip, as in an authored FK chain.
    let child = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(75., 26.),
        tip: p(75., 50.),
        color: Some(0x40ff4080),
        ..parent.clone()
    };
    let glyph = |x, name: &str| zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(x, 74.),
        tip: p(x, 74.),
        icon: name.into(),
        color: Some(0xffffffff),
        ..parent.clone()
    };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![glyph(40., "circle"), glyph(110., "square"), parent, child],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &overlay,
        [150., 110.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?;
    let mut joints_only = list.clone();
    joints_only
        .primitives
        .retain(|p| p.kind() != PrimitiveKind::BoneShaft);
    let viewport = OverlayViewport {
        extent: [150, 110],
        origin: [0.; 2],
        scale: 1.,
    };
    let full = render(viewport, Arc::new(list))?;
    let joints = render(viewport, Arc::new(joints_only))?;
    for (x, y) in [(16, 25), (20, 25), (69, 25), (73, 25), (75, 29)] {
        assert_eq!(
            pixel(&full, 150, x, y),
            pixel(&joints, 150, x, y),
            "shaft visible at ({x},{y})"
        );
    }
    assert_ne!(pixel(&full, 150, 43, 25), pixel(&joints, 150, 43, 25));
    let dial = |x, y| pixel(&full, 150, x, y)[2];
    let face = dial(40, 59);
    assert!(face.abs_diff(expected([1., 1., 1., 0.36])[2]) <= 1);
    for x in [40, 110] {
        assert_eq!(dial(x, 59), face);
        assert!(face < dial(x + 15, 75));
        // Both corners of the flat inner end, and the wider base at the rim.
        for y in [72, 75] {
            assert_eq!(dial(x - 6, y), face);
            assert!(dial(x + 4, y) > face);
        }
        for y in [70, 77] {
            assert_eq!(dial(x + 4, y), face);
            assert!(dial(x + 20, y) > face);
        }
    }
    Ok(())
}

#[test]
fn circle_bone_rim_stays_round_at_maximum_zoom() -> anyhow::Result<()> {
    use zipzi_editor_core::{MAX_ZOOM, OverlayBone, canvas_style::BoneScreenSize};

    let mut render = super::bone_renderer()?;
    let center = 320.5;
    let icon_size = 2.;
    let scale = BoneScreenSize::new(icon_size, MAX_ZOOM, 0.).glyph_scale;
    let extent = [640, 640];
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![OverlayBone {
                display_color: None,
                origin: p(center, center),
                tip: p(center, center),
                zoom: MAX_ZOOM,
                icon_size,
                icon_angle: 0.37,
                icon: "circle".into(),
                color: Some(0xffffffff),
                foreground: false,
                scale_y: 1.,
                icon_order: 0,
                constrained: false,
                selected: false,
                hovered: false,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        extent.map(|n| n as f32),
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    let bytes = render(
        OverlayViewport {
            extent,
            scale: 1.,
            origin: [0.; 2],
        },
        list,
    )?;
    let outer_radius = 7. * scale;
    let inner_radius = 5.7 * scale;
    for degrees in 0..360 {
        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
        let red = |radius: f32| {
            let x = (center + cos * radius) as u32;
            let y = (center + sin * radius) as u32;
            pixel(&bytes, extent[0], x, y)[2]
        };
        assert_eq!(red(outer_radius - 1.5), 204, "outer rim at {degrees}°");
        assert_eq!(red(outer_radius + 1.5), 0, "outside rim at {degrees}°");
        if (90..=270).contains(&degrees) {
            assert_eq!(red(inner_radius + 1.5), 204, "inner rim at {degrees}°");
            assert_eq!(red(inner_radius - 1.5), 92, "face at {degrees}°");
        }
    }
    Ok(())
}

#[test]
fn outlined_constrained_shaft_leaves_the_center_open() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let shaft = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(12., 24.5),
        tip: p(132., 24.5),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        zoom: 6.,
        constrained: true,
        foreground: false,
        icon: String::new(),
        color: Some(0xff4040ff),
        selected: false,
        hovered: false,
    };
    let solid = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(12., 70.5),
        tip: p(132., 70.5),
        constrained: false,
        ..shaft.clone()
    };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![shaft, solid],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [144., 92.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [144 * scale, 92 * scale];
        let bytes = render(
            OverlayViewport {
                extent,
                scale: scale as f32,
                origin: [0.; 2],
            },
            list.clone(),
        )?;
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        assert_eq!(sample(41, 24), [0; 4]);
        // Colored rails, solid rear half, and the regular shaft at the same station.
        for (x, y) in [(41, 17), (41, 31), (81, 24), (113, 24), (41, 70)] {
            assert!(sample(x, y)[2] > 150, "missing shaft at {x},{y} ({scale}x)");
        }
        // Part of the flared collar lies beside the pivot, before its axial tangent.
        assert!(sample(21, 65)[2] > 50);
        // The fuller regular flank still narrows toward the authored tip.
        assert!(sample(85, 74)[2] > 15);
        assert_eq!(sample(85, 77)[2], 0);
        // At the edge of the nose, the constrained shaft still has more coverage.
        assert!(sample(130, 25)[2] > sample(130, 71)[2]);
        assert_eq!(sample(134, 24), [0; 4]);
    }
    Ok(())
}

#[test]
fn translucent_bone_centers_match_and_cross_ticks_are_uniform() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let center = p(40.5, 40.5);
    let cross = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: center,
        tip: center,
        icon: String::new(),
        icon_angle: std::f32::consts::FRAC_PI_2,
        icon_size: 1.5,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 4.,
        foreground: false,
        color: Some(0xffff0080),
        selected: false,
        hovered: false,
    };
    let shaft = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(20.5, 20.5),
        tip: p(25.5, 80.5),
        ..cross.clone()
    };
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![shaft, cross],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let faces = CanvasDrawList::new(
        &snapshot,
        [100.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?;
    let list = Arc::new(faces);
    for scale in [1, 2] {
        let viewport = OverlayViewport {
            extent: [100 * scale; 2],
            scale: scale as f32,
            origin: [0.; 2],
        };
        let bytes = render(viewport, list.clone())?;
        let sample = |x, y| pixel(&bytes, 100 * scale, x * scale, y * scale);
        let core = sample(40, 40);
        let pivot_edge = sample(47, 40);
        assert_eq!(core[..3], [15, 31, 31]);
        assert_eq!(sample(20, 20), core);
        assert_eq!(pivot_edge[..3], [0, 102, 102]);
        assert_eq!(pivot_edge[3], core[3]);
        let middle = sample(40, 70);
        assert_eq!(middle[..3], pivot_edge[..3]);
        for y in [59, 61, 79, 82] {
            assert_eq!(sample(40, y), middle);
        }
    }
    Ok(())
}

#[test]
fn cross_outlines_follow_thin_strokes_symmetrically() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let center = p(40., 40.);
    for icon in ["", "cross"] {
        for icon_angle in [0., std::f32::consts::FRAC_PI_2] {
            let snapshot = OverlaySnapshot {
                geometry: zipzi_editor_core::OverlayGeometry {
                    bones: vec![zipzi_editor_core::OverlayBone {
                        display_color: None,
                        origin: center,
                        tip: center,
                        zoom: 3.,
                        icon_size: 1.,
                        icon_angle,
                        icon: icon.into(),
                        color: Some(0xffffffff),
                        foreground: false,
                        scale_y: 1.,
                        icon_order: 0,
                        constrained: false,
                        selected: false,
                        hovered: false,
                    }],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            };
            let list = Arc::new(CanvasDrawList::new(
                &snapshot,
                [80.; 2],
                CanvasPalette::new(false),
                CanvasOptions::default(),
            )?);
            for scale in [1, 2] {
                let width = 80 * scale;
                let bytes = render(
                    OverlayViewport {
                        extent: [width; 2],
                        scale: scale as f32,
                        origin: [0.; 2],
                    },
                    list.clone(),
                )?;
                let sample = |y| {
                    let [_, _, r, a] = pixel(&bytes, width, 51 * scale, y);
                    a - r
                };
                let y = 40 * scale;
                let mut peak = 0;
                for d in 0..(5 * scale) {
                    let above = sample(y - d - 1);
                    let below = sample(y + d);
                    assert!(
                        above.abs_diff(below) <= 2,
                        "{icon:?} at {icon_angle}: {above}, {below}"
                    );
                    peak = peak.max(above);
                }
                assert!(
                    peak > 12,
                    "missing outline for {icon:?} at angle {icon_angle} and {scale}x: peak {peak}"
                );
                assert_eq!(sample(y + 6 * scale), 0);
            }
        }
    }
    Ok(())
}

#[test]
fn transformed_ik_icon_covers_later_bones_and_mesh_markers_on_gpu() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    let center = p(30., 30.);
    let ik = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: center,
        tip: center,
        icon: "arrowRight".into(),
        icon_angle: -std::f32::consts::FRAC_PI_2,
        icon_size: 2.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 1.,
        foreground: true,
        color: Some(0xff0000ff),
        selected: false,
        hovered: false,
    };
    let other = zipzi_editor_core::OverlayBone {
        display_color: None,
        foreground: false,
        icon_angle: 0.,
        color: Some(0x0000ffff),
        ..ik.clone()
    };
    let parent = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(13., 48.),
        tip: p(13., 48.),
        icon_order: 2,
        color: Some(0xff0000ff),
        ..other.clone()
    };
    let child = zipzi_editor_core::OverlayBone {
        display_color: None,
        tip: p(43., 48.),
        icon: String::new(),
        icon_order: 1,
        color: Some(0x00ff00ff),
        ..parent.clone()
    };
    let sleeve = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(4., 8.5),
        tip: p(56., 8.5),
        icon: String::new(),
        icon_order: 4,
        ..parent.clone()
    };
    let cloak = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(18., 8.5),
        tip: p(48., 8.5),
        icon_order: 3,
        color: Some(0xffffffff),
        ..sleeve.clone()
    };
    let arrow = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(40., 8.5),
        tip: p(40., 8.5),
        icon_order: 1,
        color: Some(0x000000ff),
        ..other.clone()
    };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bones: vec![ik, other, parent, child, cloak, sleeve, arrow],
            vertices: vec![OverlayVertex {
                id: 0,
                position: center,
                kind: K::Mesh,
                selected: true,
                hovered: false,
                editable: true,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [60.; 2],
        CanvasPalette {
            mesh_selected: [0., 1., 0., 1.],
            ..CanvasPalette::new(false)
        },
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [60 * scale; 2];
        let bytes = render(
            OverlayViewport {
                extent,
                scale: scale as f32,
                origin: [0.; 2],
            },
            list.clone(),
        )?;
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        // At the center the red IK glyph blends directly over the green mesh marker.
        assert_eq!(sample(30, 30), [0, 51, 204, 255]);
        assert_eq!(sample(30, 23)[..3], [41, 0, 204]);
        assert_eq!(sample(23, 31)[..3], [204, 0, 0]);
        // The red sleeve covers both the white joint and shaft. The black control covers both.
        for x in [18, 24] {
            let [b, g, r, _] = sample(x, 8);
            assert!(
                r >= 204 && g <= 51 && b <= 51,
                "overlap at {x}: {r} {g} {b}"
            );
        }
        assert!(sample(40, 8)[2] <= 51);
        // The parent's red glyph covers the child's green joint center.
        let [b, g, r, _] = sample(12, 48);
        assert!(r > 2 * g && r > 2 * b);
    }
    Ok(())
}

#[test]
fn square_face_rotates_and_outline_tracks_its_perimeter() -> anyhow::Result<()> {
    let mut render = super::bone_renderer()?;
    for angle in [0., std::f32::consts::FRAC_PI_2] {
        let overlay = OverlaySnapshot {
            geometry: zipzi_editor_core::OverlayGeometry {
                bones: vec![zipzi_editor_core::OverlayBone {
                    display_color: None,
                    origin: p(60.5, 52.5),
                    tip: p(60.5, 52.5),
                    zoom: 6.,
                    icon_size: 1.5,
                    icon_angle: angle,
                    icon: "square".into(),
                    color: Some(0xffffffff),
                    foreground: false,
                    scale_y: 1.,
                    icon_order: 0,
                    constrained: false,
                    selected: false,
                    hovered: false,
                }],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [122.; 2],
            CanvasPalette::new(false),
            CanvasOptions::default(),
        )?);
        for scale in [1., 2.] {
            let width = (122. * scale) as u32;
            let bytes = render(
                OverlayViewport {
                    extent: [width; 2],
                    scale,
                    origin: [0.; 2],
                },
                list.clone(),
            )?;
            let sample =
                |x: f32, y: f32| pixel(&bytes, width, (scale * x) as u32, (scale * y) as u32);
            let face = sample(48., 41.)[2];
            assert!(face.abs_diff(expected([1., 1., 1., 0.36])[2]) <= 1);
            let right = sample(72., 52.)[2];
            let down = sample(60., 64.)[2];
            let (notch, face_next_to_notch) = if angle == 0. {
                (right, down)
            } else {
                (down, right)
            };
            assert!(notch > face);
            assert_eq!(face_next_to_notch, face);
            let mut peak = 0;
            for y in (90. * scale) as u32..(98. * scale) as u32 {
                let [_, _, r, a] = pixel(&bytes, width, (48. * scale) as u32, y);
                let mirror = (105. * scale) as u32 - y - 1;
                let [_, _, other_r, other_a] = pixel(&bytes, width, (48. * scale) as u32, mirror);
                let edge = a - r;
                assert!(
                    edge.abs_diff(other_a - other_r) <= 3,
                    "uneven outline at {y}"
                );
                peak = peak.max(edge);
            }
            assert!(peak > 50, "missing square outline");
            assert_eq!(sample(48., 104.), [0; 4]);
        }
    }
    Ok(())
}

#[test]
fn icon_outline_stays_half_a_logical_pixel_at_maximum_zoom() -> anyhow::Result<()> {
    use zipzi_editor_core::{MAX_ZOOM, OverlayBone, canvas_style::BoneScreenSize};

    let mut render = super::bone_renderer()?;
    let center = 160.5;
    for zoom in [3., MAX_ZOOM] {
        let overlay = OverlaySnapshot {
            geometry: zipzi_editor_core::OverlayGeometry {
                bones: vec![OverlayBone {
                    display_color: None,
                    origin: p(center, center),
                    tip: p(center, center),
                    zoom,
                    icon_size: 1.,
                    icon_angle: 0.,
                    icon: "square".into(),
                    color: Some(0xffffffff),
                    foreground: false,
                    scale_y: 1.,
                    icon_order: 0,
                    constrained: false,
                    selected: false,
                    hovered: false,
                }],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let side = 322.;
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [side; 2],
            CanvasPalette::new(false),
            CanvasOptions::default(),
        )?);
        for scale in [1., 2.] {
            let width = (side * scale) as u32;
            let bytes = render(
                OverlayViewport {
                    extent: [width; 2],
                    scale,
                    origin: [0.; 2],
                },
                list.clone(),
            )?;
            let left = (center - 6.5 * BoneScreenSize::new(1., zoom, 0.).glyph_scale) * scale;
            let y = (center * scale) as u32;
            let center_x = left.floor() as u32;
            let ink: u32 = (center_x - 4..=center_x + 3)
                .map(|x| {
                    let [_, _, red, alpha] = pixel(&bytes, width, x, y);
                    u32::from(alpha.saturating_sub(red))
                })
                .sum();
            let expected =
                (255. * 0.8 * BONE_OUTLINE_OPACITY * BONE_OUTLINE_WIDTH * scale).round() as u32;
            assert!(
                ink.abs_diff(expected) <= 3,
                "outline at {zoom} zoom and {scale}x scale: {ink}, expected {expected}"
            );
        }
    }
    Ok(())
}
