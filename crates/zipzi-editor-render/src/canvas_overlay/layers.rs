use super::*;
use zipzi_editor_core::WeightPie;

const WEIGHT_INK: u32 = 0x121721;

impl Builder {
    pub(super) fn weight_fills(&mut self, overlay: &OverlaySnapshot) {
        for triangle in &overlay.weight_triangles {
            let [(a, _), (b, _), (c, _)] = *triangle;
            let [ra, rb, rc] = triangle.map(|(_, rgba)| (rgba >> 8) as f32);
            let [aa, ab, ac] = triangle.map(|(_, rgba)| (rgba as u8) as f32 / 255.);
            self.push(CanvasPrimitive {
                geometry: [a.x, a.y, b.x, b.y],
                parameters: [PrimitiveKind::VertexColorTriangle.to_tag(), c.x, c.y, 0.],
                color: [aa, ab, ac, 0.],
                border: [ra, rb, rc, 0.],
            });
        }
        if overlay.glue_weight_opacity > 0. {
            for mesh in &overlay.glue_weight_meshes {
                for (points, influences) in &mesh.triangles {
                    self.push(CanvasPrimitive {
                        geometry: [points[0].x, points[0].y, points[1].x, points[1].y],
                        parameters: [
                            PrimitiveKind::GradientTriangle.to_tag(),
                            points[2].x,
                            points[2].y,
                            0.,
                        ],
                        color: rgb_color(GLUE_WEIGHT_A, overlay.glue_weight_opacity),
                        border: [
                            influences[0],
                            influences[1],
                            influences[2],
                            GLUE_WEIGHT_B as f32,
                        ],
                    });
                }
            }
        }
        if let Some(weights) = &overlay.selection_weights {
            for (points, influences) in &weights.triangles {
                self.push(CanvasPrimitive {
                    geometry: [points[0].x, points[0].y, points[1].x, points[1].y],
                    parameters: [
                        PrimitiveKind::WeightedTriangle.to_tag(),
                        points[2].x,
                        points[2].y,
                        0.,
                    ],
                    color: weights.color,
                    border: [influences[0], influences[1], influences[2], 0.],
                });
            }
        }
    }

    pub(super) fn scene_lines(
        &mut self,
        overlay: &OverlaySnapshot,
        p: CanvasPalette,
        bones: &[BoneGeometry<'_>],
    ) {
        let mesh = p.object_colors.mesh.unwrap_or(p.mesh);
        self.mesh_lines(
            &overlay.lines,
            &overlay.mesh_styles,
            |s| &s.lines,
            1.,
            alpha(mesh, 0.45),
            0.9,
            false,
        );
        self.lines(
            &overlay.reference_lines,
            style::IDLE_LINE_WIDTH,
            alpha(p.mesh, 0.5),
        );
        self.dashes(
            &overlay.image_bounds,
            style::IDLE_LINE_WIDTH,
            alpha(p.image_bounds, 0.55),
        );
        self.mesh_lines(
            &overlay.automatic_lines,
            &overlay.mesh_styles,
            |s| &s.automatic_lines,
            style::IDLE_LINE_WIDTH,
            alpha(mesh, 0.55),
            0.65,
            true,
        );
        if let Some(o) = overlay.origin_crosshair {
            self.line(
                [o.x - 10., o.y],
                [o.x + 10., o.y],
                1.,
                [224. / 255., 85. / 255., 85. / 255., 0.6],
            );
            self.line(
                [o.x, o.y - 10.],
                [o.x, o.y + 10.],
                1.,
                [85. / 255., 181. / 255., 85. / 255., 0.6],
            );
        }
        self.lines(&overlay.guide_lines, 0.5, alpha(p.mesh, 0.18));
        self.mesh_lines(
            &overlay.accent_lines,
            &overlay.mesh_styles,
            |s| &s.accent_lines,
            1.,
            alpha(mesh, 0.8),
            1.,
            false,
        );
        self.mesh_lines(
            &overlay.hover_lines,
            &overlay.mesh_styles,
            |s| &s.hover_lines,
            1.,
            mesh,
            1.,
            false,
        );
        self.dashes(&overlay.bone_parent_links, 1., BONE_PARENT_LINK_COLOR);
        self.bones(bones, BoneLayer::Normal, p.object_colors.bone);
        for d in &overlay.deformers {
            let opacity = if d.outline_only {
                if d.hovered {
                    0.75
                } else {
                    style::WARP_OUTLINE_OPACITY
                }
            } else if d.hovered {
                0.5
            } else if d.selected {
                0.32
            } else {
                0.2
            };
            let color = p.object_colors.warp.unwrap_or(p.mesh);
            let color = d.display_color.map_or(color, object_rgb);
            self.lines(
                &d.lines,
                style::line_width(d.selected),
                alpha(color, opacity),
            );
        }
        self.lines(
            &overlay.bezier_lines,
            style::ACTIVE_LINE_WIDTH,
            alpha(p.deformer, 0.28),
        );
        self.lines(&overlay.bezier_tangents, 1., alpha(p.deformer, 0.85));
        self.lines(
            &overlay.gizmo_lines,
            style::IDLE_LINE_WIDTH,
            alpha(p.deformer, 0.45),
        );
        self.lines(&overlay.warp_frame_lines, 1., alpha(p.deformer_frame, 0.95));
        for glue in &overlay.glues {
            self.dashes(
                &glue.pairs,
                style::line_width(glue.selected),
                alpha(p.glue, if glue.hovered { 1. } else { 0.85 }),
            );
        }
    }

    pub(super) fn scene_markers(&mut self, overlay: &OverlaySnapshot, p: CanvasPalette) {
        let markers = |ownership: Option<Color>| {
            std::array::from_fn::<_, 8, _>(|flags| {
                let (color, mut border) = control_colors(
                    flags & 1 != 0,
                    flags & 2 != 0,
                    flags & 4 != 0,
                    ownership.unwrap_or(p.mesh_selected),
                    p,
                );
                if let Some(tint) = ownership
                    && flags & 4 != 0
                {
                    border = if flags & 2 != 0 {
                        [
                            tint[0] * 0.5 + 0.5,
                            tint[1] * 0.5 + 0.5,
                            tint[2] * 0.5 + 0.5,
                            1.,
                        ]
                    } else if flags & 1 != 0 {
                        [0.08, 0.08, 0.08, 1.]
                    } else {
                        tint
                    };
                }
                let r = style::POINT_RADIUS;
                color
                    .iter()
                    .chain(&border)
                    .all(|v| v.is_finite())
                    .then_some(CanvasPrimitive {
                        geometry: [0., 0., r, r],
                        parameters: [PrimitiveKind::Marker.to_tag(), r, 1., 0.],
                        color,
                        border,
                    })
            })
        };
        let mesh_markers: Vec<_> = if !overlay.mesh_styles.iter().any(|s| s.color_index.is_some()) {
            vec![(0..overlay.vertices.len(), markers(None))]
        } else {
            overlay
                .mesh_styles
                .iter()
                .map(|s| {
                    (
                        s.vertices.clone(),
                        markers(
                            s.display_color
                                .map(object_rgb)
                                .or_else(|| s.color_index.map(mesh_edit_color)),
                        ),
                    )
                })
                .collect()
        };
        for grid in [true, false] {
            for emphasized in [false, true] {
                for (range, markers) in &mesh_markers {
                    for v in overlay
                        .vertices
                        .get(range.clone())
                        .unwrap_or_default()
                        .iter()
                        .filter(|v| {
                            (v.kind == K::WarpGrid) == grid
                                && (v.selected || v.hovered) == emphasized
                        })
                    {
                        if v.kind == K::Mesh {
                            let flags = usize::from(v.selected)
                                | (usize::from(v.hovered) << 1)
                                | (usize::from(v.editable) << 2);
                            if let Some(mut marker) = markers[flags] {
                                let [x, y] = pt(v.position);
                                let r = style::POINT_RADIUS;
                                if x.is_finite()
                                    && y.is_finite()
                                    && x + r + 1. >= 0.
                                    && y + r + 1. >= 0.
                                    && x - r - 1. <= self.extent[0]
                                    && y - r - 1. <= self.extent[1]
                                {
                                    marker.geometry[0] = x;
                                    marker.geometry[1] = y;
                                    self.push_visible(marker);
                                }
                            }
                        } else {
                            self.vertex(v, p);
                        }
                    }
                }
            }
        }
        if let Some(weights) = &overlay.selection_weights {
            for &(position, weight, kind) in &weights.points {
                let r = if kind == K::WarpGrid {
                    style::WARP_GRID_POINT_RADIUS
                } else {
                    style::POINT_RADIUS
                };
                let mut color = weights.color;
                for c in &mut color[..3] {
                    *c = 1. - (1. - *c) * weight;
                }
                color[3] = 1.;
                self.marker(
                    pt(position),
                    [r; 2],
                    if kind == K::Mesh { r } else { 0. },
                    1.,
                    color,
                    [0., 0., 0., 1.],
                );
            }
        }
        self.weight_markers(&overlay.weight_pies, p);
        for h in &overlay.handles {
            if h.movement {
                // The application paints Kit's standard Move SVG above this surface.
                continue;
            }
            self.control(
                [h.position.x, h.position.y],
                style::POINT_RADIUS,
                h.round || h.tangent,
                h.selected || h.tangent,
                h.hovered,
                h.editable,
                p.deformer,
                p,
            );
        }
        // Highest-priority coincident endpoint wins. Spatial buckets keep seams linear.
        let mut buckets: [Vec<_>; 16] = std::array::from_fn(|_| Vec::new());
        for v in overlay.glues.iter().flat_map(|g| &g.points) {
            let priority =
                v.state as usize * 4 + usize::from(v.selected) * 2 + usize::from(v.hovered);
            buckets[priority].push(v);
        }
        let mut cells = std::collections::HashMap::<(i64, i64), usize>::new();
        let mut kept = Vec::<(Point, Option<usize>)>::new();
        for v in buckets.into_iter().flatten().rev() {
            let pos = [v.position.x, v.position.y];
            if !pos.iter().all(|v| v.is_finite()) {
                continue;
            }
            let cell = ((pos[0] * 2.).floor() as i64, (pos[1] * 2.).floor() as i64);
            if (-1..=1).any(|dx: i64| {
                (-1..=1).any(|dy: i64| {
                    cells
                        .get(&(cell.0.saturating_add(dx), cell.1.saturating_add(dy)))
                        .is_some_and(|&first| {
                            std::iter::successors(Some(first), |&slot| kept[slot].1).any(|slot| {
                                let (p, _) = kept[slot];
                                (p[0] - pos[0]).hypot(p[1] - pos[1]) < 0.5
                            })
                        })
                })
            }) {
                continue;
            }
            let previous = cells.insert(cell, kept.len());
            kept.push((pos, previous));
            match v.state {
                GluePointState::Binding | GluePointState::Editable => self.marker(
                    pos,
                    [style::POINT_RADIUS; 2],
                    0.,
                    1.,
                    if v.selected {
                        p.mesh_selected
                    } else {
                        p.hollow
                    },
                    if v.hovered { p.deformer } else { p.glue },
                ),
                GluePointState::Reference => self.marker(
                    pos,
                    [style::POINT_RADIUS; 2],
                    0.,
                    1.,
                    [0.; 4],
                    alpha(p.glue, if v.hovered { 1. } else { 0.4 }),
                ),
                GluePointState::Restricted => self.control(
                    pos,
                    style::POINT_RADIUS,
                    false,
                    false,
                    v.hovered,
                    false,
                    p.glue,
                    p,
                ),
            }
        }
    }

    fn weight_markers(&mut self, pies: &[WeightPie], palette: CanvasPalette) {
        let selection = pies.iter().any(|pie| pie.selected);
        for pie in pies.iter().filter(|pie| !pie.selected) {
            if pie.slices.is_empty() {
                continue;
            }
            let (radius, backing, opacity) = if selection {
                (4.1, rgb_color(0x212533, 0.78), 0.78)
            } else {
                (4.5, palette.hollow, 1.)
            };
            self.marker(
                pt(pie.position),
                [radius + 1.; 2],
                radius + 1.,
                0.,
                backing,
                [0.; 4],
            );
            self.weight_slices(pie, radius, opacity);
        }
        if !selection {
            return;
        }
        // Draw the selection one layer at a time. No neighboring outline can
        // overpaint a selected vertex's weight colors, even at low zoom.
        let ink = rgb_color(WEIGHT_INK, 1.);
        let selected = pies.iter().filter(|pie| pie.selected);
        for (r, color) in [(style::WEIGHT_RING_RADIUS, ink), (8., [1.; 4]), (6., ink)] {
            for pie in selected.clone() {
                self.marker(pt(pie.position), [r; 2], r, 0., color, [0.; 4]);
            }
        }
        for pie in selected {
            self.weight_slices(pie, 5., 1.);
        }
    }

    fn weight_slices(&mut self, pie: &WeightPie, r: f32, opacity: f32) {
        let total: f32 = pie.slices.iter().map(|(_, w)| w).sum();
        if total <= 0. {
            return;
        }
        let center = pt(pie.position);
        let point = |angle: f32| [center[0] + r * angle.cos(), center[1] + r * angle.sin()];
        let mut from = -std::f32::consts::FRAC_PI_2;
        for &(rgb, weight) in &pie.slices {
            let arc = std::f32::consts::TAU * weight / total;
            let steps = (arc * r / 2.).ceil().max(1.) as usize;
            let group = self.triangle_group();
            for i in 0..steps {
                self.triangle_in_group(
                    center,
                    point(from + arc * i as f32 / steps as f32),
                    point(from + arc * (i + 1) as f32 / steps as f32),
                    rgb_color(rgb, opacity),
                    group,
                );
            }
            from += arc;
        }
    }

    pub(super) fn bone_handles(
        &mut self,
        overlay: &OverlaySnapshot,
        p: CanvasPalette,
        bones: &[BoneGeometry<'_>],
        options: CanvasOptions,
    ) {
        if self.editing_bone_weights {
            return;
        }
        let restrictions = &overlay.feedback.bone_handle_restrictions;
        let handle_color = |reason: &Option<String>| {
            if reason.is_some() {
                p.restricted
            } else {
                p.bone_handle
            }
        };
        // Keep the selected pivot center with the transform handles, above IK and mesh controls.
        for shape in bones.iter().filter(|shape| shape.bone.selected) {
            let radius = shape.joint_radius * (1. - PIVOT_RIM_FRACTION);
            let opacity = shape
                .bone
                .color
                .map_or(1., |rgba| (rgba as u8) as f32 / 255.);
            self.marker(
                pt(shape.bone.origin),
                [radius; 2],
                radius,
                0.,
                alpha(handle_color(&restrictions.translate), opacity),
                [0.; 4],
            );
        }
        if options.lines {
            // Keep the arrow visible even when the parent tip coincides with a joint.
            for &(child_root, parent_tip) in &overlay.bone_parent_links {
                self.bone_parent_arrowhead(child_root, parent_tip);
            }
        }
        let handle = p.bone_handle;
        if let Some(ring) = overlay.bone_ring {
            if options.lines {
                if let Some(edges) = overlay.bone_scale_edges {
                    let opacity =
                        if overlay.feedback.active_gesture == Some(CanvasGestureKind::Rotate) {
                            0.55
                        } else {
                            1.
                        };
                    for ((a, c), restriction) in edges.into_iter().zip([
                        &restrictions.scale_x,
                        &restrictions.scale_y,
                        &restrictions.scale_y,
                    ]) {
                        let handle = handle_color(restriction);
                        self.dashes(&[(a, c)], 0.9, alpha(handle, opacity * 0.62));
                        let (dx, dy) = (c.x - a.x, c.y - a.y);
                        let fraction = (10. / dx.hypot(dy).max(1.)).min(0.26);
                        let at = |t: f32| [a.x + t * dx, a.y + t * dy];
                        self.capsule(
                            at(0.5 - fraction),
                            at(0.5 + fraction),
                            1.25,
                            alpha(handle, opacity),
                        );
                    }
                }
                let origin = pt(ring.origin);
                let [dx, dy] = ring.direction;
                let nub = [origin[0] + ring.radius * dx, origin[1] + ring.radius * dy];
                // Paint the two silhouettes together so the nub joins the ring without a seam.
                for (margin, ink) in [
                    (BONE_OUTLINE_WIDTH, rgb_color(0, BONE_OUTLINE_OPACITY)),
                    (0., handle_color(&restrictions.rotate)),
                ] {
                    let radius = ring.radius + margin;
                    self.marker(
                        origin,
                        [radius; 2],
                        radius,
                        1.75 + 2. * margin,
                        [0.; 4],
                        ink,
                    );
                    let dot = 2.75 + margin;
                    self.marker(nub, [dot; 2], dot, 0., ink, [0.; 4]);
                }
            }
            if options.markers
                && let Some((tip, editable)) = overlay.bone_length_handle
            {
                let [dx, dy] = ring.direction;
                let at = |t: f32| [tip.x - t * dy, tip.y + t * dx];
                self.capsule(
                    at(-3.5),
                    at(3.5),
                    1.25,
                    if editable { handle } else { p.restricted },
                );
            }
        }
        if let Some(grips) = overlay.bone_shear_handles {
            use CanvasGestureKind::{BoneShearX, BoneShearY};
            let hint = overlay.feedback.bone_handle_hint;
            let focused =
                overlay.bone_ring.is_none() || matches!(hint, Some(BoneShearX | BoneShearY));
            let origin = grips.origin;
            if focused && options.lines {
                let corner = ViewportPoint {
                    x: grips.x.x + grips.y.x - origin.x,
                    y: grips.x.y + grips.y.y - origin.y,
                };
                let wash = alpha(handle, 0.055);
                let group = self.triangle_group();
                self.triangle_in_group(pt(origin), pt(grips.x), pt(corner), wash, group);
                self.triangle_in_group(pt(corner), pt(grips.y), pt(origin), wash, group);
                self.dashes(
                    &[(corner, grips.x), (corner, grips.y)],
                    0.8,
                    alpha(handle, 0.48),
                );
            }
            for (point, gesture, restriction) in [
                (grips.x, BoneShearX, &restrictions.shear_x),
                (grips.y, BoneShearY, &restrictions.shear_y),
            ] {
                let ink = handle_color(restriction);
                let (dx, dy) = (point.x - origin.x, point.y - origin.y);
                let radius = dx.hypot(dy).max(1.);
                let (x, y) = (dx / radius, dy / radius);
                let hot = hint == Some(gesture);
                if options.lines && overlay.bone_ring.is_none() {
                    self.line(
                        [origin.x + x * 4., origin.y + y * 4.],
                        [point.x - x * 4., point.y - y * 4.],
                        1.,
                        alpha(ink, if hot { 0.9 } else { 0.55 }),
                    );
                }
                if options.markers {
                    self.shear_arc(pt(origin), [x, y], radius, ink, hot);
                }
            }
        }
    }

    // A short concentric arc with the same rounded ends and rim as the scale grips.
    fn shear_arc(&mut self, origin: Point, [x, y]: Point, radius: f32, ink: Color, hot: bool) {
        let (span, width) = if hot { (7., 1.55) } else { (5.5, 1.12) };
        let directions: [Point; 7] = std::array::from_fn(|i| {
            let sin = (i as f32 - 3.) * span / (3. * radius);
            let cos = (1. - sin * sin).max(0.).sqrt();
            [x * cos - y * sin, y * cos + x * sin]
        });
        let at = |[u, v]: Point, r: f32| [origin[0] + r * u, origin[1] + r * v];
        for (margin, color) in [
            (BONE_OUTLINE_WIDTH, rgb_color(0, BONE_OUTLINE_OPACITY)),
            (0., ink),
        ] {
            let half = width + margin;
            let group = self.triangle_group();
            for [a, b] in directions.array_windows() {
                let outer_a = at(*a, radius + half);
                let outer_b = at(*b, radius + half);
                let inner_a = at(*a, radius - half);
                let inner_b = at(*b, radius - half);
                self.triangle_in_group(outer_a, outer_b, inner_a, color, group);
                self.triangle_in_group(inner_a, outer_b, inner_b, color, group);
            }
            for end in [directions[0], directions[6]] {
                self.marker(at(end, radius), [half; 2], half, 0., color, [0.; 4]);
            }
        }
    }

    pub(super) fn selection_feedback(
        &mut self,
        overlay: &OverlaySnapshot,
        p: CanvasPalette,
    ) -> Result<()> {
        if let Some((a, c)) = overlay.marquee {
            let min = [a.x.min(c.x), a.y.min(c.y)];
            let max = [a.x.max(c.x), a.y.max(c.y)];
            self.marker(
                [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.],
                [(max[0] - min[0]) / 2., (max[1] - min[1]) / 2.],
                0.,
                0.,
                alpha(p.selection_region, 0.12),
                [0.; 4],
            );
            self.lines(
                &[
                    (a, ViewportPoint { x: c.x, y: a.y }),
                    (ViewportPoint { x: c.x, y: a.y }, c),
                    (c, ViewportPoint { x: a.x, y: c.y }),
                    (ViewportPoint { x: a.x, y: c.y }, a),
                ],
                1.,
                p.selection_region,
            );
        }
        if overlay.lasso.len() >= 2 {
            self.polygon(&overlay.lasso, alpha(p.selection_region, 0.12))?;
            for pair in overlay.lasso.windows(2) {
                self.line(pt(pair[0]), pt(pair[1]), 1., p.selection_region);
            }
            // Keep the legacy eight-pixel closure cadence, including its 4096 bound.
            let first = pt(overlay.lasso[0]);
            let last = pt(*overlay.lasso.last().unwrap());
            let steps = ((first[0] - last[0]).hypot(first[1] - last[1]) / 8.)
                .ceil()
                .clamp(1., 4096.) as usize;
            let at = |t| {
                [
                    last[0] + (first[0] - last[0]) * t,
                    last[1] + (first[1] - last[1]) * t,
                ]
            };
            for i in 0..steps {
                self.line(
                    at(i as f32 / steps as f32),
                    at((i as f32 + 0.5) / steps as f32),
                    1.,
                    alpha(p.selection_region, 0.7),
                );
            }
        }
        if let Some(brush) = overlay.selection_brush {
            let center = pt(brush.position);
            let r = brush.radius;
            if brush.shape == zipzi_editor_core::BrushShape::Circle {
                self.marker(center, [r; 2], r, 1., [0.; 4], p.selection_region);
            } else {
                let h = if brush.shape == zipzi_editor_core::BrushShape::Line {
                    r * 0.1
                } else {
                    r
                };
                let (sin, cos) = brush.angle.to_radians().sin_cos();
                let corners = [[-r, -h], [r, -h], [r, h], [-r, h]]
                    .map(|[x, y]| [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos]);
                for i in 0..4 {
                    self.line(corners[i], corners[(i + 1) % 4], 1., p.selection_region);
                }
            }
            // An erase stroke has a minus sign distinct from ordinary painting.
            if brush.operation == zipzi_editor_core::CanvasSelectionOperation::Remove {
                self.line(
                    [center[0] - 4., center[1]],
                    [center[0] + 4., center[1]],
                    1.,
                    p.selection_region,
                );
            }
        }
        Ok(())
    }
}
