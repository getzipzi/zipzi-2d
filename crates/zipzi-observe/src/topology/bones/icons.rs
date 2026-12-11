//! Screen-space line drawings for authored controller names. Paths are centered
//! on the pivot in a 12-unit square, with positive Y pointing down the PNG.
use super::{Canvas, ObservationError, Point};
use kurbo::{BezPath, PathEl};
use std::{collections::HashMap, sync::LazyLock};
use tiny_skia::{LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform};

const GLYPHS: &[(&str, &str)] = &[
    ("bone", "M-5 1L-3 -2L6 0L-3 2Z"),
    ("cross", "M-5 0H5 M0 -5V5"),
    ("circle", "M5 0A5 5 0 1 0 -5 0A5 5 0 1 0 5 0Z M5 0H3"),
    ("square", "M-4 -4H4V4H-4Z"),
    ("triangle", "M0 -5L5 4H-5Z"),
    ("diamond", "M0 -5L5 0L0 5L-5 0Z"),
    (
        "ik",
        "M4 0A4 4 0 1 0 -4 0A4 4 0 1 0 4 0Z M-6 0H-3 M6 0H3 M0 -6V-3 M0 6V3",
    ),
    ("straightLine", "M-5 0H5"),
    ("T", "M-5 -4H5 M0 -4V5"),
    ("chevron", "M-4 -3L0 2L4 -3"),
    ("rotate", "M4 -2A4.5 4.5 0 1 0 4 2 M4 -5V-2H1"),
    (
        "arrows",
        "M-6 0H6 M0 -6V6 M-4 -2L-6 0L-4 2 M4 -2L6 0L4 2 M-2 -4L0 -6L2 -4 M-2 4L0 6L2 4",
    ),
    ("arrowLeftRight", "M-6 0H6 M-3 -3L-6 0L-3 3 M3 -3L6 0L3 3"),
    ("arrowUpDown", "M0 -6V6 M-3 -3L0 -6L3 -3 M-3 3L0 6L3 3"),
    ("arrowLeft", "M-5 0H5 M-1 -4L-5 0L-1 4"),
    ("arrowRight", "M-5 0H5 M1 -4L5 0L1 4"),
    ("arrowUp", "M0 -5V5 M-4 -1L0 -5L4 -1"),
    ("arrowDown", "M0 -5V5 M-4 1L0 5L4 1"),
    (
        "arrowsB",
        "M-4 -4L4 4 M-4 4L4 -4 M-4 -1V-4H-1 M1 -4H4V-1 M4 1V4H1 M-1 4H-4V1",
    ),
    ("sword", "M-5 5L-2 2 M-4 0L0 4 M-2 1L3 -5L5 -5L5 -3L-1 2Z"),
    ("shield", "M0 -5L5 -3V0Q4 3 0 6Q-4 3 -5 0V-3Z"),
    ("gun", "M-5 -3H5V0H-1L-3 5H-5L-3 0H-5Z"),
    (
        "muzzleFlash",
        "M-5 0L1 -2L0 -5L3 -2L6 -3L4 0L6 3L2 2L0 5L0 2Z",
    ),
    (
        "crosshair",
        "M5 0A5 5 0 1 0 -5 0A5 5 0 1 0 5 0 M-6 0H-2 M6 0H2 M0 -6V-2 M0 6V2",
    ),
    (
        "fire",
        "M-1 5Q-7 3 -3 -2Q-2 0 -1 0Q1 -3 0 -6Q6 -1 4 3Q3 5 -1 5Z",
    ),
    (
        "eye",
        "M-6 0Q0 -7 6 0Q0 7 -6 0Z M2 0A2 2 0 1 0 -2 0A2 2 0 1 0 2 0",
    ),
    ("mouth", "M-6 0Q-2 -4 0 -2Q2 -4 6 0Q0 7 -6 0Z M-6 0Q0 2 6 0"),
    ("speechBubble", "M-5 -4H5V2H0L-4 5V2H-5Z"),
    (
        "handLeft",
        "M-4 0L-5 -2L-3 -3L-1 -1V-5H1V-2L4 -3V2Q4 5 0 5Q-2 5 -4 0Z",
    ),
    (
        "handRight",
        "M4 0L5 -2L3 -3L1 -1V-5H-1V-2L-4 -3V2Q-4 5 0 5Q2 5 4 0Z",
    ),
    ("footLeft", "M1 -5H4V4H-5V2L0 0Z"),
    ("footRight", "M-1 -5H-4V4H5V2L0 0Z"),
    (
        "gear",
        "M-2 -5H2L2 -3L5 -2V2L3 2L2 5H-2L-2 3L-5 2V-2L-3 -2Z M2 0A2 2 0 1 0 -2 0A2 2 0 1 0 2 0",
    ),
    (
        "particles",
        "M-5 0H-1 M-3 -2V2 M0 -4H4 M2 -6V-2 M2 3H6 M4 1V5",
    ),
    ("diamondB", "M0 -6L5 0L0 6L-5 0Z M0 -2L2 0L0 2L-2 0Z"),
    (
        "spiral",
        "M0 0Q-1 -2 -2 0Q-3 3 1 3Q6 3 5 -1Q4 -7 -2 -5Q-7 -3 -5 3",
    ),
    ("star", "M0 -6L2 -2L6 -1L3 2L4 6L0 4L-4 6L-3 2L-6 -1L-2 -2Z"),
    ("asterisk", "M0 -5V5 M-5 -3L5 3 M-5 3L5 -3"),
    ("warning", "M0 -5L6 5H-6Z M0 -1V1 M0 3V3.2"),
    (
        "batwing",
        "M-6 -4Q-3 -2 0 -1Q3 -2 6 -4L5 3Q3 0 2 3Q1 1 0 5Q-2 1 -3 3Q-4 0 -5 3Z",
    ),
    ("wing", "M-5 4Q-4 -3 6 -5Q4 0 1 1L3 1Q1 4 -5 4Z"),
    ("pencil", "M-5 5L-4 1L3 -6L6 -3L-1 4Z M1 -4L4 -1"),
    (
        "suiteClubs",
        "M0 0C-6 -5 5 -7 2 -1C8 -3 6 5 1 2L2 5H-2L-1 2C-7 6 -8 -3 0 0Z",
    ),
    ("suiteDiamonds", "M0 -6L4 0L0 6L-4 0Z"),
    ("suiteHearts", "M0 5C-11 -3 -3 -8 0 -3C4 -8 11 -3 0 5Z"),
    (
        "suiteSpades",
        "M0 -6Q-9 1 -3 3Q-1 3 0 1L-2 5H2L0 1Q3 5 5 1Q6 -1 0 -6Z",
    ),
    (
        "flower",
        "M0 -2C-5 -9 -7 -2 -2 0C-9 3 -3 8 0 2C3 8 9 3 2 0C7 -3 4 -8 0 -2Z",
    ),
    ("bowtie", "M-5 -4L5 4V-4L-5 4Z"),
    ("tophat", "M-6 4H6 M-3 4L-4 -5H4L3 4 M-3 1H3"),
    ("shoe", "M-5 -3L-2 -1L0 -2L2 1L5 2V4H-5Z"),
    ("drop", "M0 -6Q-8 4 -1 5Q7 6 3 -1Z"),
    ("leaf", "M-4 4Q-6 -4 5 -5Q6 4 -4 4Z M-5 5L2 -2"),
    ("lightning", "M1 -6L-5 1H-1L-2 6L5 -2H1Z"),
];

fn path(data: &str) -> Path {
    let mut p = PathBuilder::new();
    for el in BezPath::from_svg(data)
        .expect("valid observation icon")
        .elements()
    {
        match *el {
            PathEl::MoveTo(a) => p.move_to(a.x as f32, a.y as f32),
            PathEl::LineTo(a) => p.line_to(a.x as f32, a.y as f32),
            PathEl::QuadTo(a, b) => p.quad_to(a.x as f32, a.y as f32, b.x as f32, b.y as f32),
            PathEl::CurveTo(a, b, c) => p.cubic_to(
                a.x as f32, a.y as f32, b.x as f32, b.y as f32, c.x as f32, c.y as f32,
            ),
            PathEl::ClosePath => p.close(),
        }
    }
    p.finish().expect("nonempty observation icon")
}

static ICONS: LazyLock<HashMap<String, Path>> = LazyLock::new(|| {
    let mut paths: HashMap<_, _> = GLYPHS
        .iter()
        .map(|&(name, data)| (name.to_string(), path(data)))
        .collect();
    for numeral in ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"] {
        let mut p = PathBuilder::new();
        let step = (12. / numeral.len() as f32).min(4.);
        for (i, c) in numeral.chars().enumerate() {
            let x = (i as f32 + 0.5 - numeral.len() as f32 / 2.) * step;
            let w = step * 0.42;
            match c {
                'I' => {
                    p.move_to(x, -4.);
                    p.line_to(x, 4.);
                }
                'V' => {
                    p.move_to(x - w, -4.);
                    p.line_to(x, 4.);
                    p.line_to(x + w, -4.);
                }
                _ => {
                    p.move_to(x - w, -4.);
                    p.line_to(x + w, 4.);
                    p.move_to(x + w, -4.);
                    p.line_to(x - w, 4.);
                }
            }
        }
        paths.insert(format!("roman{numeral}"), p.finish().unwrap());
    }
    paths
});

pub(super) fn get(name: &str) -> Option<&'static Path> {
    if name.is_empty() {
        None
    } else {
        ICONS.get(name)
    }
}

pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    path: &Path,
    origin: Point,
    angle: f64,
    scale: f64,
    color: [u8; 4],
) -> Result<(), ObservationError> {
    // Include the rotated corners, round caps and the contrasting outer stroke.
    let pad = 10. * scale + 2.;
    if origin.0 < -pad
        || origin.0 > canvas.width as f64 + pad
        || origin.1 < -pad
        || origin.1 > canvas.height as f64 + pad
    {
        return Ok(());
    }
    canvas.spend(2 * ((pad * 2.).ceil() as usize).pow(2))?;
    let (s, c) = angle.sin_cos();
    let transform = Transform::from_row(
        (c * scale) as f32,
        (s * scale) as f32,
        (-s * scale) as f32,
        (c * scale) as f32,
        origin.0 as f32,
        origin.1 as f32,
    );
    let mut pixels =
        PixmapMut::from_bytes(canvas.rgba, canvas.width as u32, canvas.height as u32).unwrap();
    let mut paint = Paint::default();
    for (width, ink) in [(1.25 + 1. / scale, super::outline(color)), (1.25, color)] {
        let [r, g, b, a] = ink;
        paint.set_color_rgba8(r, g, b, a);
        pixels.stroke_path(
            path,
            &paint,
            &Stroke {
                width: width as f32,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            },
            transform,
            None,
        );
    }
    Ok(())
}
