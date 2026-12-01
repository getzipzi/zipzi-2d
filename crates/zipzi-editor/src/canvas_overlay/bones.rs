use super::*;
use gpui_kit::{FillOptions, FillRule, PathBuilder, PathStyle};
use zipzi_editor_render::canvas_overlay::{BONE_OUTLINE_OPACITY, BONE_OUTLINE_WIDTH};

fn outline_color(alpha: f32) -> [f32; 4] {
    [0., 0., 0., alpha * BONE_OUTLINE_OPACITY]
}

fn paint_outlined(
    window: &mut impl Painter,
    face_color: [f32; 4],
    trace: impl Fn(&mut PathBuilder, bool),
) {
    let mut outline = PathBuilder::fill().with_style(PathStyle::Fill(
        FillOptions::default().with_fill_rule(FillRule::EvenOdd),
    ));
    trace(&mut outline, true);
    trace(&mut outline, false);
    if let Ok(path) = outline.build() {
        window.paint_path(path, color(outline_color(face_color[3])));
    }
    let mut face = PathBuilder::fill();
    trace(&mut face, false);
    if let Ok(path) = face.build() {
        window.paint_path(path, color(face_color));
    }
}

pub(super) fn paint_joints(
    run: &[CanvasPrimitive],
    origin: Point<Pixels>,
    window: &mut impl Painter,
) {
    let point_at = |x, y| origin + point(px(x), px(y));
    let circle = run[0].kind() == K::BoneCircle;
    for joint in run {
        let [x, y, radius, _] = joint.geometry;
        let (inner, face, rim) = if circle {
            (joint.parameters[3], joint.border, joint.color)
        } else {
            (radius - joint.parameters[2], joint.color, joint.border)
        };
        let disc = |r: f32, ink| {
            fill(
                Bounds::new(point_at(x - r, y - r), size(px(2. * r), px(2. * r))),
                color(ink),
            )
            .corner_radii(px(r))
        };
        window.paint_quad(
            disc(radius + BONE_OUTLINE_WIDTH, [0.; 4])
                .border_widths(px(BONE_OUTLINE_WIDTH))
                .border_color(color(outline_color(rim[3]))),
        );
        window.paint_quad(
            disc(radius, [0.; 4])
                .border_widths(px(radius - inner))
                .border_color(color(rim)),
        );
        window.paint_quad(disc(inner, face));
        if circle {
            let [_, cos, sin, _] = joint.parameters;
            let scale = radius / 7.;
            let join = (inner * inner - scale * scale).sqrt();
            let point = |u, v| point_at(x + cos * u - sin * v, y + sin * u + cos * v);
            let mut notch = gpui_kit::PathBuilder::fill();
            notch.move_to(point(0.8 * scale, -0.6 * scale));
            notch.line_to(point(join, -scale));
            notch.arc_to(
                gpui_kit::point(px(inner), px(inner)),
                px(0.),
                false,
                true,
                point(join, scale),
            );
            notch.line_to(point(0.8 * scale, 0.6 * scale));
            notch.close();
            if let Ok(path) = notch.build() {
                window.paint_path(path, color(rim));
            }
        }
    }
}

pub(super) fn paint_capsules(
    run: &[CanvasPrimitive],
    origin: Point<Pixels>,
    window: &mut impl Painter,
) {
    let point_at = |x, y| origin + point(px(x), px(y));
    for arm in run {
        let [x, y, tx, ty] = arm.geometry;
        let radius = arm.parameters[1];
        let (dx, dy) = (tx - x, ty - y);
        let len = dx.hypot(dy);
        if len == 0. {
            continue;
        }
        paint_outlined(window, arm.color, |path, expanded| {
            let radius = if expanded {
                radius + BONE_OUTLINE_WIDTH
            } else {
                radius
            };
            let (nx, ny) = (dy / len * radius, -dx / len * radius);
            let radii = point(px(radius), px(radius));
            path.move_to(point_at(x + nx, y + ny));
            path.line_to(point_at(tx + nx, ty + ny));
            path.arc_to(radii, px(0.), false, true, point_at(tx - nx, ty - ny));
            path.line_to(point_at(x - nx, y - ny));
            path.arc_to(radii, px(0.), false, true, point_at(x + nx, y + ny));
            path.close();
        });
    }
}

pub(super) fn paint_shafts(
    run: &[CanvasPrimitive],
    origin: Point<Pixels>,
    window: &mut impl Painter,
) {
    let point_at = |x, y| origin + point(px(x), px(y));
    use zipzi_editor_core::canvas_style::{bone_aperture_stations, bone_cross_section};
    for primitive in run {
        let [x, y, tx, ty] = primitive.geometry;
        let [_, width, opening, shoulder] = primitive.parameters;
        let [tip_trim, seat, nose, _] = primitive.border;
        let len = (tx - x).hypot(ty - y);
        let end = len - tip_trim;
        let heel = if seat > 0. { shoulder * 0.42 } else { 0. };
        let (dx, dy) = ((tx - x) / len, (ty - y) / len);
        let corner = |along: f32, across: f32| {
            point_at(x + dx * along - dy * across, y + dy * along + dx * across)
        };
        let [opens, peak, closes] = bone_aperture_stations(len, width, shoulder);
        let run = len - shoulder;
        let mut stations = [
            0.,
            seat * 0.85,
            seat,
            opens,
            shoulder,
            peak,
            closes,
            shoulder + 0.25 * run,
            shoulder + 0.75 * run,
            end,
        ]
        .map(|x| x.clamp(0., end));
        stations.sort_by(f32::total_cmp);
        let edges: Vec<_> = stations
            .chunk_by(|a, b| a == b)
            .map(|station| {
                let x = station[0];
                let (outer, aperture) =
                    bone_cross_section(len, width, x, [shoulder, opening, nose], seat > 0.);
                let pivot = (seat * seat - x * x).max(0.).sqrt();
                let collar = ((x - heel) / (shoulder - heel).max(1e-8)).clamp(0., 1.);
                let stroke = BONE_OUTLINE_WIDTH * collar;
                let gap = aperture - BONE_OUTLINE_WIDTH.min(0.45 * aperture);
                let fill = [outer, aperture.max(pivot).min(outer)];
                let widened = outer + stroke;
                let outlined = [widened, gap.max(pivot).min(widened)];
                (x, fill, outlined)
            })
            .collect();
        let trace = |path: &mut gpui_kit::PathBuilder, expanded: bool| {
            let widths = |fill, outlined| if expanded { outlined } else { fill };
            for side in [1., -1.] {
                let (x, fill, outlined) = edges[0];
                let [outer, _] = widths(fill, outlined);
                path.move_to(corner(x, side * outer));
                for &(x, fill, outlined) in &edges[1..] {
                    let [outer, _] = widths(fill, outlined);
                    path.line_to(corner(x, side * outer));
                }
                if expanded && tip_trim == 0. {
                    let (_, _, [outer, inner]) = edges[edges.len() - 1];
                    let cap = end + BONE_OUTLINE_WIDTH;
                    path.line_to(corner(cap, side * outer));
                    path.line_to(corner(cap, side * inner));
                }
                for &(x, fill, outlined) in edges.iter().rev() {
                    let [_, inner] = widths(fill, outlined);
                    path.line_to(corner(x, side * inner));
                }
                path.close();
            }
        };
        paint_outlined(window, primitive.color, trace);
    }
}
