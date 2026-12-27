use super::*;
use std::sync::Arc;
use zipzi_editor_core::{OverlayGlue, OverlayGluePoint};
fn p(x: f32, y: f32) -> ViewportPoint {
    ViewportPoint { x, y }
}

#[test]
fn weight_selection_keeps_all_selected_slices_above_rings_in_both_themes() {
    use zipzi_editor_core::WeightPie;
    let mut overlay = OverlaySnapshot::default();
    overlay.editing_bone_weights = true;
    overlay.weight_pies = [20., 29., 38.]
        .map(|x| WeightPie {
            position: p(x, 20.),
            selected: false,
            slices: vec![(0xff0000, 0.25), (0x00ff00, 0.75)],
        })
        .into();
    for dark in [false, true] {
        let palette = CanvasPalette::new(dark);
        let draw = |overlay| {
            CanvasDrawList::new(overlay, [60.; 2], palette, CanvasOptions::default()).unwrap()
        };
        let mut selected = overlay.clone();
        let plain = draw(&overlay);
        assert_eq!(plain.primitives[0].geometry[2], 5.5);
        assert_eq!(plain.primitives[0].color, palette.hollow);
        selected.weight_pies[0].selected = true;
        selected.weight_pies[1].selected = true;
        let list = draw(&selected);
        let markers: Vec<_> = list
            .primitives
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind() == PrimitiveKind::Marker)
            .collect();
        assert_eq!(
            markers
                .iter()
                .map(|(_, p)| p.geometry[2])
                .collect::<Vec<_>>(),
            [5.1, 9., 9., 8., 8., 6., 6.]
        );
        assert_eq!(markers[0].1.geometry[0], 38.);
        assert_eq!(markers[0].1.color[3], 0.78);
        let slices = &list.primitives[markers.last().unwrap().0 + 1..];
        for x in [20., 29.] {
            for rgb in [0xff0000, 0x00ff00] {
                assert!(slices.iter().any(|s| s.kind() == PrimitiveKind::Triangle
                    && s.geometry[0] == x
                    && s.color == rgb_color(rgb, 1.)));
            }
        }
    }
}

#[test]
fn weight_marquee_matches_standard_selection_in_both_themes() {
    let mut overlay = OverlaySnapshot::default();
    overlay.marquee = Some((p(40., 50.), p(10., 10.)));
    let mut weights = overlay.clone();
    weights.editing_bone_weights = true;
    for dark in [false, true] {
        let draw = |snapshot| {
            CanvasDrawList::new(
                snapshot,
                [60.; 2],
                CanvasPalette::new(dark),
                CanvasOptions::default(),
            )
            .unwrap()
        };
        assert_eq!(draw(&weights).primitives, draw(&overlay).primitives);
    }
}

#[test]
fn mesh_ownership_colors_distinguish_lines_and_selected_and_unselected_points() {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayMeshStyle};
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(p(10., 20.), p(90., 20.)), (p(10., 40.), p(90., 40.))],
            vertices: (0..4)
                .map(|i| OverlayVertex {
                    id: i,
                    position: p(20. + (i % 2) as f32 * 40., 20. + (i / 2) as f32 * 20.),
                    selected: i % 2 == 1,
                    hovered: false,
                    editable: true,
                    kind: K::Mesh,
                })
                .collect(),
            mesh_styles: (0..2)
                .map(|i| OverlayMeshStyle {
                    display_color: None,
                    object: ObjectRef::new(ObjectKind::Mesh, i.to_string()),
                    color_index: Some(i),
                    lines: i..i + 1,
                    vertices: i * 2..i * 2 + 2,
                    automatic_lines: 0..0,
                    accent_lines: 0..0,
                    hover_lines: 0..0,
                })
                .collect(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    for dark in [false, true] {
        let palette = CanvasPalette::new(dark);
        let list =
            CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
        assert_ne!(list.primitives[0].color, list.primitives[1].color);
        for i in 0..2 {
            let tint = mesh_edit_color(i);
            let y = 20. + i as f32 * 20.;
            let marker = |x| {
                list.primitives
                    .iter()
                    .find(|p| {
                        p.kind() == PrimitiveKind::Marker
                            && p.geometry[0] == x
                            && p.geometry[1] == y
                    })
                    .unwrap()
            };
            assert_eq!(marker(20.).border, tint);
            assert_eq!(marker(20.).color, palette.hollow);
            assert_eq!(marker(60.).color, tint);
            assert_eq!(list.primitives[i].color, alpha(tint, 0.9));
        }
    }
}

#[test]
fn custom_mesh_overlay_color_preserves_adjacent_default_lines() {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayMeshStyle};
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: (0..3)
                .map(|i| (p(10., 20. + i as f32 * 10.), p(90., 20. + i as f32 * 10.)))
                .collect(),
            mesh_styles: vec![OverlayMeshStyle {
                object: ObjectRef::new(ObjectKind::Mesh, "colored"),
                color_index: None,
                display_color: Some([20, 120, 240]),
                lines: 1..2,
                vertices: 0..0,
                automatic_lines: 0..0,
                accent_lines: 0..0,
                hover_lines: 0..0,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let mut palette = CanvasPalette::new(true);
    palette.object_colors.mesh = Some(object_rgb([90, 190, 30]));
    let list =
        CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
    assert_eq!(
        list.primitives.iter().map(|p| p.color).collect::<Vec<_>>(),
        [[90, 190, 30], [20, 120, 240], [90, 190, 30]].map(|color| alpha(object_rgb(color), 0.45)),
    );
}

#[test]
fn selection_brush_outline_uses_its_logical_radius_and_erase_marker() {
    let mut snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            selection_brush: Some(zipzi_editor_core::OverlaySelectionBrush {
                position: p(40., 50.),
                radius: 24.,
                operation: zipzi_editor_core::CanvasSelectionOperation::Replace,
                shape: zipzi_editor_core::BrushShape::Circle,
                angle: 0.,
            }),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let palette = CanvasPalette::new(true);
    let ordinary =
        CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
    assert_eq!(ordinary.primitives.len(), 1);
    assert_eq!(ordinary.primitives[0].geometry, [40., 50., 24., 24.]);
    assert_eq!(ordinary.primitives[0].color, [0.; 4]);
    snapshot.selection_brush.as_mut().unwrap().operation =
        zipzi_editor_core::CanvasSelectionOperation::Remove;
    let erase =
        CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
    assert_eq!(erase.primitives.len(), 2);
    assert_eq!(erase.primitives[1].kind(), PrimitiveKind::Line);
}
#[test]
fn ordering_keeps_bones_below_controls_and_feedback_above_controls() {
    let palette = CanvasPalette::new(true);
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(p(0., 20.), p(100., 20.))],
            bones: vec![OverlayBone {
                display_color: None,
                origin: p(10., 20.),
                tip: p(90., 20.),
                icon: String::new(),
                icon_angle: 0.,
                icon_size: 1.,
                scale_y: 1.,
                icon_order: 0,
                constrained: false,
                zoom: 1.,
                foreground: false,
                color: None,
                selected: true,
                hovered: false,
            }],
            vertices: vec![OverlayVertex {
                id: 1,
                position: p(30., 20.),
                kind: K::Warp,
                selected: false,
                hovered: true,
                editable: true,
            }],
            marquee: Some((p(15., 15.), p(60., 60.))),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list =
        CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
    let kinds: Vec<_> = list.primitives.iter().map(|p| p.kind()).collect();
    let marker = list
        .primitives
        .iter()
        .position(|v| v.kind() == PrimitiveKind::Marker && v.border == palette.deformer)
        .unwrap();
    assert!(kinds[..marker].contains(&PrimitiveKind::BoneShaft));
    assert_eq!(list.primitives[marker].border, palette.deformer);
    assert!(
        list.primitives[marker + 1..]
            .iter()
            .any(|v| v.color == alpha(palette.selection_region, 0.12))
    );
}
#[test]
fn even_odd_lasso_keeps_self_intersection_and_holes() {
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lasso: vec![p(10., 10.), p(90., 90.), p(10., 90.), p(90., 10.)],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &snapshot,
        [100.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )
    .unwrap();
    let area: f32 = list
        .primitives
        .iter()
        .filter(|p| p.kind() == PrimitiveKind::Triangle)
        .map(|p| {
            let [x, y, a, b] = p.geometry;
            let [_, c, d, _] = p.parameters;
            ((a - x) * (d - y) - (b - y) * (c - x)).abs() / 2.
        })
        .sum();
    assert!(
        (area - 3200.).abs() < 0.01,
        "self-crossing bow tie area={area}"
    );
}
#[test]
fn coincident_glue_uses_editable_selected_endpoint_and_filters_non_finite_points() {
    let palette = CanvasPalette::new(true);
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            glues: vec![OverlayGlue {
                pairs: vec![],
                selected: false,
                hovered: false,
                points: vec![
                    OverlayGluePoint {
                        position: p(20., 20.),
                        state: GluePointState::Reference,
                        selected: false,
                        hovered: true,
                    },
                    OverlayGluePoint {
                        position: p(20.2, 20.),
                        state: GluePointState::Editable,
                        selected: true,
                        hovered: false,
                    },
                    OverlayGluePoint {
                        position: p(f32::NAN, 0.),
                        state: GluePointState::Editable,
                        selected: true,
                        hovered: false,
                    },
                ],
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list =
        CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
    assert_eq!(list.primitives.len(), 1);
    assert_eq!(list.primitives[0].color, palette.mesh_selected);
    assert_eq!(list.primitives[0].border, palette.glue);
}
#[test]
fn unchanged_repaints_reuse_instances_and_hover_view_theme_invalidate() {
    let mut cache = CanvasOverlayCache::default();
    let mut snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: vec![OverlayVertex {
                id: 0,
                kind: K::WarpGrid,
                position: p(20., 20.),
                selected: false,
                hovered: false,
                editable: true,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let options = CanvasOptions::default();
    let palette = CanvasPalette::new(true);
    let a = cache
        .prepare(&snapshot, [100.; 2], palette, options)
        .unwrap();
    assert!(Arc::ptr_eq(
        &a,
        &cache
            .prepare(&snapshot, [100.; 2], palette, options)
            .unwrap()
    ));
    snapshot.vertices[0].hovered = true;
    let b = cache
        .prepare(&snapshot, [100.; 2], palette, options)
        .unwrap();
    assert!(!Arc::ptr_eq(&a, &b));
    assert_eq!(a.primitives[0].geometry, b.primitives[0].geometry);
    assert_ne!(a.primitives[0].border, b.primitives[0].border);
    let c = cache
        .prepare(&snapshot, [80.; 2], palette, options)
        .unwrap();
    assert!(!Arc::ptr_eq(&b, &c));
    assert!(!Arc::ptr_eq(
        &c,
        &cache
            .prepare(&snapshot, [80.; 2], CanvasPalette::new(false), options)
            .unwrap()
    ));
}
#[test]
fn packed_mesh_markers_match_generic_control_styles_and_clipping() {
    let palette = CanvasPalette::new(false);
    let mut snapshot = OverlaySnapshot::default();
    let extent = [100.; 2];
    for flags in 0..8 {
        for position in [p(10., 20.), p(-1., 0.), p(110., 1.), p(f32::NAN, 2.)] {
            snapshot.vertices.push(OverlayVertex {
                id: flags,
                position,
                selected: flags & 1 != 0,
                hovered: flags & 2 != 0,
                editable: flags & 4 != 0,
                kind: K::Mesh,
            });
        }
    }
    let mut reference = Builder {
        list: CanvasDrawList::default(),
        extent,
        editing_bone_weights: false,
        overflow: false,
    };
    for emphasized in [false, true] {
        for vertex in &snapshot.vertices {
            if (vertex.selected || vertex.hovered) == emphasized {
                reference.vertex(vertex, palette);
            }
        }
    }
    let list = CanvasDrawList::new(&snapshot, extent, palette, CanvasOptions::default()).unwrap();
    assert_eq!(list, reference.list);
}

#[test]
fn dashes_retain_six_pixel_phase_and_bound_offscreen_captures() {
    assert_eq!(
        dashed_segments([0., 10.], [18., 10.], [100.; 2]).collect::<Vec<_>>(),
        vec![
            ([0., 10.], [3., 10.]),
            ([6., 10.], [9., 10.]),
            ([12., 10.], [15., 10.])
        ]
    );
    assert!(dashed_segments([-1e8, 20.], [1e8, 20.], [512.; 2]).count() < 100);
    assert!(
        dashed_segments([f32::NAN, 0.], [10., 0.], [100.; 2])
            .next()
            .is_none()
    );
    assert_eq!(size_of::<CanvasPrimitive>(), 64);
}

#[test]
fn bone_parent_links_draw_red_dashes_from_the_child_and_an_arrow_at_the_parent_tip() {
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bone_parent_links: vec![(p(24., 20.), p(11., 20.))],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &overlay,
        [80.; 2],
        CanvasPalette::new(true),
        CanvasOptions::default(),
    )
    .unwrap();
    let (head, dashes) = list.primitives.split_last().unwrap();
    assert_eq!(dashes.len(), 3);
    assert_eq!(dashes[0].geometry, [24., 20., 21., 20.]);
    assert_eq!(dashes[2].geometry, [12., 20., 11., 20.]);
    assert_eq!(head.kind(), PrimitiveKind::Triangle);
    assert_eq!(head.geometry, [11., 20., 17., 17.]);
    assert_eq!(&head.parameters[1..3], &[17., 23.]);
    assert_eq!(head.color, dashes[0].color);
    assert!(dashes.iter().all(|dash| dash.kind() == PrimitiveKind::Line
        && dash.color[0] > dash.color[1] * 2.
        && dash.color[0] > dash.color[2] * 2.));
}

#[test]
fn bone_parent_arrowheads_follow_short_and_diagonal_links() {
    for (child, tip, wing_a, wing_b) in [
        (p(10., 10.), p(10., 16.), [8.5, 13.], [11.5, 13.]),
        (p(10., 10.), p(16., 18.), [11., 15.5], [15., 12.5]),
    ] {
        let overlay = OverlaySnapshot {
            geometry: zipzi_editor_core::OverlayGeometry {
                bone_parent_links: vec![(child, tip)],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let list = CanvasDrawList::new(
            &overlay,
            [80.; 2],
            CanvasPalette::new(true),
            CanvasOptions::default(),
        )
        .unwrap();
        let head = list.primitives.last().unwrap();
        assert_eq!(head.kind(), PrimitiveKind::Triangle);
        assert_eq!(head.geometry, [tip.x, tip.y, wing_a[0], wing_a[1]]);
        assert_eq!(&head.parameters[1..3], &wing_b);
    }
}

#[test]
fn long_offscreen_segments_are_clipped_before_gpu_float_arithmetic() {
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(p(-1e8, 20.), p(1e8, 20.)), (p(f32::NAN, 0.), p(1., 1.))],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &snapshot,
        [100.; 2],
        CanvasPalette::new(true),
        CanvasOptions::default(),
    )
    .unwrap();
    assert_eq!(list.primitives.len(), 1);
    assert_eq!(list.primitives[0].geometry, [-1.5, 20., 101.5, 20.]);
    assert_eq!(std::mem::offset_of!(CanvasPrimitive, parameters), 16);
    assert_eq!(std::mem::offset_of!(CanvasPrimitive, color), 32);
    assert_eq!(std::mem::offset_of!(CanvasPrimitive, border), 48);
}

#[test]
fn glue_binding_keeps_its_square_outline_and_wins_over_coincident_endpoint_markers() {
    for dark in [false, true] {
        let palette = CanvasPalette::new(dark);
        let snapshot = OverlaySnapshot {
            geometry: zipzi_editor_core::OverlayGeometry {
                glues: vec![OverlayGlue {
                    pairs: vec![],
                    selected: true,
                    hovered: false,
                    points: vec![
                        OverlayGluePoint {
                            position: p(20., 20.),
                            state: GluePointState::Editable,
                            selected: true,
                            hovered: true,
                        },
                        OverlayGluePoint {
                            position: p(20., 20.),
                            state: GluePointState::Binding,
                            selected: true,
                            hovered: false,
                        },
                    ],
                }],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let list =
            CanvasDrawList::new(&snapshot, [100.; 2], palette, CanvasOptions::default()).unwrap();
        assert_eq!(list.primitives.len(), 1);
        assert_eq!(list.primitives[0].color, palette.mesh_selected);
        assert_eq!(list.primitives[0].color[3], 1.);
        assert_eq!(list.primitives[0].border, palette.glue);
        assert_eq!(list.primitives[0].geometry[2], style::POINT_RADIUS);
        assert_eq!(list.primitives[0].parameters[1], 0.);
    }
}

#[test]
fn selected_bones_use_bright_cyan_at_authored_opacity() {
    let draw = |bone: &OverlayBone| {
        CanvasDrawList::new(
            &OverlaySnapshot {
                geometry: zipzi_editor_core::OverlayGeometry {
                    bones: vec![bone.clone()],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            },
            [100.; 2],
            CanvasPalette::new(true),
            CanvasOptions::default(),
        )
        .unwrap()
    };
    let mut bone = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(40., 40.),
        tip: p(70., 40.),
        icon: String::new(),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 1.,
        foreground: false,
        color: None,
        selected: true,
        hovered: true,
    };
    for (color, opacity) in [
        (None, 1.),
        (Some(0xfffd8bff), 1.),
        (Some(0x00edff80), 128. / 255.),
    ] {
        bone.color = color;
        let accent = rgb_color(0x00edff, opacity);
        for icon in ["", "star"] {
            bone.icon = icon.into();
            let list = draw(&bone);
            let (center, body) = list.primitives.split_last().unwrap();
            assert_eq!(center.kind(), PrimitiveKind::Marker);
            assert_eq!(center.color, rgb_color(SETUP_HANDLE, opacity));
            assert_eq!(&center.geometry[..2], &pt(bone.origin));
            assert_eq!(body[0].color, accent);
            assert_eq!(
                body.iter()
                    .filter(|p| p.kind() == PrimitiveKind::BoneJoint)
                    .count(),
                usize::from(icon.is_empty())
            );
            for primitive in &body[1..] {
                if primitive.kind() == PrimitiveKind::BoneJoint {
                    assert_eq!(primitive.border, accent);
                    assert_eq!(primitive.color, [0.; 4]);
                    assert_eq!(primitive.parameters[2], primitive.geometry[2] * 0.30);
                } else if primitive.kind() == PrimitiveKind::IconOutline {
                    assert_eq!(
                        primitive.color,
                        [0., 0., 0., accent[3] * BONE_OUTLINE_OPACITY]
                    );
                } else {
                    assert_eq!(primitive.color, accent);
                }
            }
        }
    }
    bone.color = Some(0x00edff00);
    assert!(draw(&bone).primitives.is_empty());
}

#[test]
fn skeletal_bones_draw_a_taper_and_rotate_zero_length_controls_about_the_joint() {
    let mut builder = Builder {
        list: CanvasDrawList::default(),
        extent: [100.; 2],
        editing_bone_weights: false,
        overflow: false,
    };
    let mut bone = zipzi_editor_core::OverlayBone {
        display_color: None,
        origin: p(40., 40.),
        tip: p(20., 40.),
        icon: String::new(),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 1.,
        foreground: false,
        color: Some(0x334dff80),
        selected: false,
        hovered: false,
    };
    let color = [0.2, 77. / 255., 1., (128. / 255.) * BONE_SHAFT_OPACITY];
    builder.bones(
        &BoneGeometry::prepare(std::slice::from_ref(&bone)),
        BoneLayer::Normal,
        None,
    );
    let shaft = builder.list.primitives[0];
    assert_eq!(shaft.kind(), PrimitiveKind::BoneShaft);
    assert_eq!(shaft.geometry, [40., 40., 20., 40.]);
    assert_eq!(shaft.color, color);
    assert!(shaft.parameters[1] > 0. && shaft.parameters[3] < 20.);
    assert_eq!(builder.list.primitives.len(), 2);
    let joint = builder.list.primitives[1];
    assert_eq!(joint.kind(), PrimitiveKind::BoneJoint);
    assert_eq!(joint.border, color);
    assert_eq!(
        joint.color,
        [
            0.15 + 0.15 * color[0],
            0.15 + 0.15 * color[1],
            0.30,
            (128. / 255.) * BONE_CONTROL_OPACITY,
        ]
    );
    assert!(joint.color[2] < color[2]);
    assert_eq!(joint.parameters[2], joint.geometry[2] * 0.30);
    let [short, long] = [12., 120.].map(|length| style::BoneScreenSize::new(1., 1., length));
    assert!(long.shaft_half_width > short.shaft_half_width);
    assert!(long.joint_radius > short.joint_radius);
    assert_eq!(long.glyph_scale, short.glyph_scale);
    for zoom in [0.5, 4.] {
        let [short_zoomed, long_zoomed] =
            [12., 120.].map(|length| style::BoneScreenSize::new(1., zoom, length * zoom));
        let width_gain = (long_zoomed.shaft_half_width - short_zoomed.shaft_half_width) / zoom;
        let radius_gain = (long_zoomed.joint_radius - short_zoomed.joint_radius) / zoom;
        assert!((width_gain - (long.shaft_half_width - short.shaft_half_width)).abs() < 1e-5);
        assert!((radius_gain - (long.joint_radius - short.joint_radius)).abs() < 1e-5);
    }
    for length in [12., 120.] {
        for zoom in [0.5, 2., 4.] {
            bone.zoom = zoom;
            bone.tip = p(bone.origin.x + length * zoom, bone.origin.y);
            for size in [0., 0.5, 1., 2.] {
                builder.list.primitives.clear();
                bone.icon_size = size;
                builder.bones(
                    &BoneGeometry::prepare(std::slice::from_ref(&bone)),
                    BoneLayer::Normal,
                    None,
                );
                if size == 0. {
                    assert!(builder.list.primitives.is_empty());
                    continue;
                }
                let projected = style::BoneScreenSize::new(size, zoom, length * zoom);
                let shaft = builder.list.primitives[0];
                assert_eq!(shaft.parameters[1], projected.shaft_half_width);
                assert_eq!(shaft.geometry[2], bone.origin.x + length * zoom);
                let radius = builder.list.primitives[1].geometry[2];
                assert_eq!(radius, projected.joint_radius);
            }
        }
    }
    builder.list.primitives.clear();
    bone.origin = p(50., 50.);
    bone.tip = bone.origin;
    bone.icon = "arrowLeftRight".into();
    bone.icon_angle = std::f32::consts::FRAC_PI_2;
    bone.icon_size = 1.25;
    bone.zoom = 2.;
    builder.bones(
        &BoneGeometry::prepare(std::slice::from_ref(&bone)),
        BoneLayer::Normal,
        None,
    );
    let color = [0.2, 77. / 255., 1., (128. / 255.) * BONE_CONTROL_OPACITY];
    let glyph = crate::bone_icons::get("arrowLeftRight").unwrap();
    let scale = style::BoneScreenSize::new(bone.icon_size, bone.zoom, 0.).glyph_scale;
    let mesh = glyph.mesh(scale).unwrap();
    let (outline, fill) = builder.list.primitives.split_at(mesh.outline.len());
    for primitive in outline {
        assert_eq!(primitive.kind(), PrimitiveKind::IconOutline);
        assert_eq!(
            primitive.color,
            [0., 0., 0., color[3] * BONE_OUTLINE_OPACITY]
        );
    }
    assert_eq!(fill.len(), mesh.fill.len());
    for (primitive, triangle) in fill.iter().zip(&mesh.fill) {
        assert_eq!(primitive.kind(), PrimitiveKind::Triangle);
        assert_eq!(primitive.color, color);
        let [[x1, y1], [x2, y2], _] = *triangle;
        for (actual, expected) in primitive.geometry.iter().zip([
            50. - scale * y1,
            50. + scale * x1,
            50. - scale * y2,
            50. + scale * x2,
        ]) {
            assert!((actual - expected).abs() < 1e-4);
        }
    }
    bone.foreground = true;
    // The center is outside the old fixed-size cull margin, but the glyph is visible.
    builder.list.primitives.clear();
    bone.origin = p(50., -12.);
    bone.tip = bone.origin;
    builder.bones(
        &BoneGeometry::prepare(std::slice::from_ref(&bone)),
        BoneLayer::Ik,
        None,
    );
    assert!(!builder.list.primitives.is_empty());
    builder.list.primitives.clear();
    bone.color = Some(0);
    builder.bones(
        &BoneGeometry::prepare(std::slice::from_ref(&bone)),
        BoneLayer::Ik,
        None,
    );
    assert!(builder.list.primitives.is_empty());
}

#[test]
fn custom_glyph_scales_uniformly_with_y_and_keeps_a_pickable_pivot_at_zero() {
    let mut bone = OverlayBone {
        display_color: None,
        origin: p(50., 50.),
        tip: p(100., 50.),
        icon: "arrowLeftRight".into(),
        icon_angle: 0.,
        icon_size: 2.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 1.,
        foreground: false,
        color: None,
        selected: true,
        hovered: false,
    };
    let measure = |bone: &OverlayBone| {
        let list = CanvasDrawList::new(
            &OverlaySnapshot {
                geometry: zipzi_editor_core::OverlayGeometry {
                    bones: vec![bone.clone()],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            },
            [200.; 2],
            CanvasPalette::new(true),
            CanvasOptions::default(),
        )
        .unwrap();
        let mut bounds = [0_f32; 2];
        for triangle in list
            .primitives
            .iter()
            .filter(|p| p.kind() == PrimitiveKind::Triangle)
        {
            for [x, y] in [
                [triangle.geometry[0], triangle.geometry[1]],
                [triangle.geometry[2], triangle.geometry[3]],
                [triangle.parameters[1], triangle.parameters[2]],
            ] {
                bounds[0] = bounds[0].max((x - bone.origin.x).abs());
                bounds[1] = bounds[1].max((y - bone.origin.y).abs());
            }
        }
        let pivot = list.primitives.last().unwrap();
        assert_eq!(pivot.kind(), PrimitiveKind::Marker);
        (bounds, *pivot)
    };
    let (unit, pivot) = measure(&bone);
    assert!(unit.iter().all(|v| *v > 0.));
    bone.tip.x += 70.;
    assert_eq!(measure(&bone), (unit, pivot));
    bone.tip = bone.origin;
    assert_eq!(measure(&bone), (unit, pivot));
    for scale_y in [-2., 0., 2.] {
        bone.scale_y = scale_y;
        let (bounds, root) = measure(&bone);
        assert_eq!(root, pivot);
        for i in 0..2 {
            assert!((bounds[i] - unit[i] * scale_y.abs()).abs() < 0.001);
        }
    }
}

#[test]
fn bone_rotation_ring_has_one_direction_nub_and_stays_still_under_hover() {
    let mut overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            bone_ring: Some(zipzi_editor_core::BoneTransformRing {
                origin: p(40., 50.),
                radius: 22.,
                direction: [0., -1.],
            }),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let draw = |overlay: &OverlaySnapshot| {
        CanvasDrawList::new(
            overlay,
            [100.; 2],
            CanvasPalette::new(true),
            CanvasOptions::default(),
        )
        .unwrap()
        .primitives
    };
    let idle = draw(&overlay);
    let red: Vec<_> = idle
        .iter()
        .filter(|prim| {
            prim.kind() == PrimitiveKind::Marker
                && (prim.color == rgb_color(SETUP_HANDLE, 1.)
                    || prim.border == rgb_color(SETUP_HANDLE, 1.))
        })
        .collect();
    assert_eq!(red.len(), 2);
    assert_eq!(&red[0].geometry[..2], &[40., 50.]);
    assert_eq!(&red[1].geometry[..2], &[40., 28.]);
    for operation in [CanvasGestureKind::Rotate, CanvasGestureKind::Move] {
        overlay.feedback.bone_handle_hint = Some(operation);
        assert_eq!(draw(&overlay), idle);
    }

    overlay.feedback.bone_handle_restrictions.rotate =
        Some("Rotation is driven by a constraint".into());
    let disabled = draw(&overlay);
    let restricted = CanvasPalette::new(true).restricted;
    assert!(
        disabled
            .iter()
            .any(|p| p.geometry[..2] == [40., 50.] && p.border == restricted)
    );
    assert!(
        disabled
            .iter()
            .any(|p| p.geometry[..2] == [40., 28.] && p.color == restricted)
    );
    overlay.bone_scale_edges = Some([
        (p(90., 30.), p(90., 70.)),
        (p(60., 30.), p(90., 30.)),
        (p(60., 70.), p(90., 70.)),
    ]);
    overlay.feedback.bone_handle_restrictions.scale_y = Some("Scale Y is read-only".into());
    let grips: Vec<_> = draw(&overlay)
        .into_iter()
        .filter(|p| p.kind() == PrimitiveKind::Capsule)
        .map(|p| p.color)
        .collect();
    assert_eq!(grips, [rgb_color(SETUP_HANDLE, 1.), restricted, restricted]);

    let mut cache = CanvasOverlayCache::default();
    let mut prepare = |overlay: &OverlaySnapshot| {
        cache
            .prepare(
                overlay,
                [100.; 2],
                CanvasPalette::new(true),
                CanvasOptions::default(),
            )
            .unwrap()
    };
    let original = prepare(&overlay);
    let mut renamed = overlay.clone();
    renamed.feedback.bone_handle_restrictions.scale_y = Some("Scale Y is constrained".into());
    renamed.feedback.hovered_object_label = Some("New feedback".into());
    assert!(Arc::ptr_eq(&renamed.geometry, &overlay.geometry));
    assert!(Arc::ptr_eq(&prepare(&renamed), &original));
    renamed.feedback.bone_handle_restrictions.scale_y = None;
    assert!(!Arc::ptr_eq(&prepare(&renamed), &original));
}
