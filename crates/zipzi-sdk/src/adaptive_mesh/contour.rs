// SPDX-License-Identifier: MIT
// PSD2Live AlphaEdgePreprocessor, MeshWrap and AdaptiveMeshGenerator contour port.
use super::geometry::*;
use super::{check_running, MeshError, MeshSettings};
use geo::{unary_union, Area, Coord, Polygon, Rect, Simplify};
use std::collections::BTreeMap;

pub(super) fn domains(
    width: usize,
    height: usize,
    alpha: &[u8],
    s: &MeshSettings,
    keep_running: &impl Fn() -> bool,
) -> Result<Vec<Loops>, MeshError> {
    let threshold = s.alpha_threshold.max(1);
    let mut horizontal = vec![0u8; alpha.len()];
    let mut blur = horizontal.clone();
    for y in 0..height {
        check_running(keep_running)?;
        for x in 0..width {
            let at = |x| alpha[y * width + x] as u32;
            horizontal[y * width + x] =
                ((at(x.saturating_sub(1)) + 2 * at(x) + at((x + 1).min(width - 1)) + 2) / 4) as u8;
        }
    }
    let mut hist = [0usize; 256];
    let mut count = 0;
    for y in 0..height {
        check_running(keep_running)?;
        for x in 0..width {
            let at = |y| horizontal[y * width + x] as u32;
            let v =
                ((at(y.saturating_sub(1)) + 2 * at(y) + at((y + 1).min(height - 1)) + 2) / 4) as u8;
            blur[y * width + x] = v;
            if v > 0 {
                hist[v as usize] += 1;
                count += 1;
            }
        }
    }
    if count == 0 {
        return Err(MeshError::Empty);
    }
    let rank = (count as f64 * 0.95).ceil() as usize;
    let mut sum = 0;
    let mut p95 = 255;
    for (i, n) in hist.iter().enumerate().skip(1) {
        sum += n;
        if sum >= rank {
            p95 = i;
            break;
        }
    }
    let hard = threshold.max((p95 as f64 * 0.45 + 0.5) as u8);
    let mut mask: Vec<bool> = alpha
        .iter()
        .zip(blur)
        .map(|(&a, b)| a >= threshold && (a >= hard || b >= hard))
        .collect();
    if let Some(closing) = ClosingRaster::new(width, height, s.wrap)? {
        closing.apply(width, height, &mut mask);
    }
    if s.spine_compatible {
        fill_enclosed_background(width, height, &mut mask, keep_running)?;
    }
    // Union pixel squares with merged runs. This replaces the Kotlin raster edge tracer;
    // coordinates remain pixel edges, and the same 0.35/1.0 simplification is applied.
    let mut active = BTreeMap::new();
    let mut rects = vec![];
    for y in 0..=height {
        check_running(keep_running)?;
        let mut next = BTreeMap::new();
        if y < height {
            let mut x = 0;
            while x < width {
                if !mask[y * width + x] {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < width && mask[y * width + x] {
                    x += 1
                }
                let start = active.remove(&(left, x)).unwrap_or(y);
                next.insert((left, x), start);
            }
        }
        for ((l, r), start) in active {
            rects.push(
                Rect::new(
                    Coord {
                        x: l as f64,
                        y: start as f64,
                    },
                    Coord {
                        x: r as f64,
                        y: y as f64,
                    },
                )
                .to_polygon(),
            );
        }
        active = next;
        if rects.len() + active.len() > 262144 {
            return Err(MeshError::Limit);
        }
    }
    if rects.is_empty() {
        return Err(MeshError::Empty);
    }
    let polygons = unary_union(&rects);
    let largest = polygons
        .0
        .iter()
        .map(Area::unsigned_area)
        .fold(0., f64::max);
    let minimum = 6_f64.max(24_f64.min(largest * 0.0002));
    let mut result = vec![];
    for p in &polygons.0 {
        check_running(keep_running)?;
        if p.unsigned_area() < minimum && p.unsigned_area() < largest {
            continue;
        }
        let mut raw = polygon_loops(p);
        let normalized;
        let p = if separate_touching_holes(&mut raw) {
            normalized = Polygon::new(
                raw[0]
                    .iter()
                    .copied()
                    .chain(raw[0].first().copied())
                    .collect::<Vec<_>>()
                    .into(),
                raw[1..]
                    .iter()
                    .map(|r| {
                        r.iter()
                            .copied()
                            .chain(r.first().copied())
                            .collect::<Vec<_>>()
                            .into()
                    })
                    .collect(),
            );
            &normalized
        } else {
            p
        };
        let simplified = polygon_loops(&p.simplify(0.35));
        if valid_domain(&simplified) {
            result.push(simplified)
        } else if valid_domain(&raw) {
            // Simplification must not reintroduce a contact or lose a valid domain.
            result.push(raw)
        } else {
            return Err(MeshError::Geometry("invalid raster contour"));
        }
    }
    Ok(result)
}

// Trace exterior background by shared pixel edges. Filling the mask before
// polygon extraction also absorbs islands enclosed inside a hole without
// producing overlapping triangles. The source texture stays untouched.
fn fill_enclosed_background(
    width: usize,
    height: usize,
    mask: &mut [bool],
    keep_running: &impl Fn() -> bool,
) -> Result<(), MeshError> {
    let mut outside = vec![false; mask.len()];
    let mut pending = Vec::new();
    let mut visit = |i: usize, pending: &mut Vec<usize>| {
        if !mask[i] && !outside[i] {
            outside[i] = true;
            pending.push(i);
        }
    };
    for x in 0..width {
        visit(x, &mut pending);
        visit((height - 1) * width + x, &mut pending);
    }
    for y in 0..height {
        visit(y * width, &mut pending);
        visit((y + 1) * width - 1, &mut pending);
    }
    let mut processed = 0usize;
    while let Some(i) = pending.pop() {
        if processed.is_multiple_of(4096) {
            check_running(keep_running)?;
        }
        processed += 1;
        let x = i % width;
        if x > 0 {
            visit(i - 1, &mut pending);
        }
        if x + 1 < width {
            visit(i + 1, &mut pending);
        }
        if i >= width {
            visit(i - width, &mut pending);
        }
        if i + width < mask.len() {
            visit(i + width, &mut pending);
        }
    }
    for (pixel, exterior) in mask.iter_mut().zip(outside) {
        *pixel = !exterior;
    }
    Ok(())
}

fn polygon_loops(p: &Polygon<f64>) -> Loops {
    std::iter::once(p.exterior())
        .chain(p.interiors())
        .enumerate()
        .map(|(i, r)| {
            orient(
                r.0.iter().take(r.0.len() - 1).map(|p| [p.x, p.y]).collect(),
                i == 0,
            )
        })
        .collect()
}

fn separate_touching_holes(loops: &mut Loops) -> bool {
    // Diagonally adjacent background pixels can leave a hole kissing the shell
    // (or another hole) at one grid corner. Pixel-square union permits that, but
    // CDT needs disjoint constraint rings. Bevel only the convex hole corner,
    // toward the hole interior, by at most 1/4 working pixel on each edge.
    // This removes no pixel centers and leaves the shell and other corners intact.
    let mut changed = false;
    for i in 1..loops.len() {
        let ring = &loops[i];
        let mut separated = Vec::with_capacity(ring.len());
        for (k, &p) in ring.iter().enumerate() {
            let previous = ring[(k + ring.len() - 1) % ring.len()];
            let next = ring[(k + 1) % ring.len()];
            let contact = (0..loops.len()).filter(|&j| j != i).any(|j| {
                (0..loops[j].len())
                    .any(|n| on_segment(p, loops[j][n], loops[j][(n + 1) % loops[j].len()]))
            });
            if contact && cross(previous, p, next) < -EPS {
                changed = true;
                let trim = 0.25_f64
                    .min(distance(p, previous) * 0.25)
                    .min(distance(p, next) * 0.25);
                separated.push(snap(lerp(p, previous, trim / distance(p, previous))));
                separated.push(snap(lerp(p, next, trim / distance(p, next))));
            } else {
                separated.push(p);
            }
        }
        loops[i] = separated;
    }
    changed
}

fn squared_distance(w: usize, h: usize, mask: &[bool]) -> Vec<f64> {
    let inf = 1e30;
    let mut out = vec![inf; w * h];
    for x in 0..w {
        let mut last = None;
        for y in 0..h {
            if mask[y * w + x] {
                last = Some(y)
            }
            if let Some(k) = last {
                out[y * w + x] = ((y - k) * (y - k)) as f64;
            }
        }
        last = None;
        for y in (0..h).rev() {
            if mask[y * w + x] {
                last = Some(y)
            }
            if let Some(k) = last {
                out[y * w + x] = out[y * w + x].min(((k - y) * (k - y)) as f64);
            }
        }
    }
    let mut v = vec![0usize; w];
    let mut z = vec![0.; w + 1];
    for y in 0..h {
        let f = out[y * w..(y + 1) * w].to_vec();
        let mut k = 0;
        v[0] = 0;
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        for q in 1..w {
            let intersection =
                |p: usize| (f[q] + (q * q) as f64 - f[p] - (p * p) as f64) / (2. * (q - p) as f64);
            let mut s = intersection(v[k]);
            while s <= z[k] && k > 0 {
                k -= 1;
                s = intersection(v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
        let mut j = 0;
        for q in 0..w {
            while z[j + 1] < (q as f64) {
                j += 1
            }
            let d = q as f64 - v[j] as f64;
            out[y * w + q] = d * d + f[v[j]];
        }
    }
    out
}
pub(super) struct ClosingRaster {
    width: usize,
    height: usize,
    pad: usize,
    radius: f64,
}

impl ClosingRaster {
    pub(super) fn new(w: usize, h: usize, wrap: f64) -> Result<Option<Self>, MeshError> {
        if wrap < 1. {
            return Ok(None);
        }
        let radius = wrap * 0.5;
        let pad = radius.ceil() as usize + 1;
        let width = w + pad * 2;
        let height = h + pad * 2;
        if width * height > 64 * 1024 * 1024 {
            return Err(MeshError::Limit);
        }
        Ok(Some(Self {
            width,
            height,
            pad,
            radius,
        }))
    }

    pub(super) fn workspace_bytes(&self) -> usize {
        // One mask and one distance field, plus the v, z and f rows in squared_distance.
        self.width * self.height * (size_of::<bool>() + size_of::<f64>())
            + self.width * (size_of::<usize>() + 2 * size_of::<f64>())
            + size_of::<f64>()
    }

    fn apply(&self, w: usize, h: usize, mask: &mut [bool]) {
        let Self {
            width: pw,
            height: ph,
            pad,
            radius,
        } = *self;
        let mut padded = vec![false; pw * ph];
        for y in 0..h {
            padded[(y + pad) * pw + pad..(y + pad) * pw + pad + w]
                .copy_from_slice(&mask[y * w..(y + 1) * w]);
        }
        let distances = squared_distance(pw, ph, &padded);
        for (outside, distance) in padded.iter_mut().zip(distances) {
            *outside = distance > radius * radius;
        }
        let distances = squared_distance(pw, ph, &padded);
        for y in 0..h {
            for x in 0..w {
                mask[y * w + x] |= distances[(y + pad) * pw + x + pad] > radius * radius;
            }
        }
    }
}

fn turn(a: Point, b: Point, c: Point) -> f64 {
    dot(normal(sub(b, a)), normal(sub(c, b)))
        .clamp(-1., 1.)
        .acos()
}
fn supported_turn(p: &[Point], i: usize, support: f64) -> f64 {
    let n = p.len();
    let mut before = i;
    let mut after = i;
    let mut walked = 0.;
    for _ in 0..n - 1 {
        let next = (before + n - 1) % n;
        walked += distance(p[before], p[next]);
        before = next;
        if walked >= support {
            break;
        }
    }
    walked = 0.;
    for _ in 0..n - 1 {
        let next = (after + 1) % n;
        walked += distance(p[after], p[next]);
        after = next;
        if walked >= support {
            break;
        }
    }
    turn(p[before], p[i], p[after])
}
pub(super) fn interleave(p: &[Point]) -> Vec<Point> {
    (0..p.len())
        .flat_map(|i| [p[i], snap(lerp(p[i], p[(i + 1) % p.len()], 0.5))])
        .collect()
}
pub(super) fn guide(raw: &[Point], spacing: f64) -> Vec<Point> {
    // Coarser controls suppress staircase curvature; exact rings remain for recovery.
    let line: geo::LineString<f64> = raw
        .iter()
        .chain(std::iter::once(&raw[0]))
        .map(|p| (p[0], p[1]))
        .collect();
    let simplified = Polygon::new(line, vec![]).simplify(1.);
    let r = simplified.exterior();
    let mut controls: Vec<_> = r.0[..r.0.len() - 1].iter().map(|p| [p.x, p.y]).collect();
    if controls.len() < 3 {
        controls = raw.to_vec()
    }
    for _ in 0..2 {
        controls = (0..controls.len())
            .map(|i| {
                let a = controls[(i + controls.len() - 1) % controls.len()];
                let b = controls[i];
                let c = controls[(i + 1) % controls.len()];
                let delta = sub(mul(add(add(a, mul(b, 2.)), c), 0.25), b);
                let max_move = 0.55 * (1. - turn(a, b, c) / std::f64::consts::PI * 0.62);
                add(
                    b,
                    mul(
                        delta,
                        (max_move / distance(delta, [0., 0.]).max(EPS)).min(1.),
                    ),
                )
            })
            .collect();
    }
    for strength in [1., 0.55, 0.25, 0.] {
        let sampled = sample_bezier(&controls, spacing, strength);
        if sampled.len() >= 6
            && simple(&sampled)
            && (0..sampled.len())
                .all(|i| distance(sampled[i], sampled[(i + 1) % sampled.len()]) >= 0.075)
        {
            return sampled;
        }
    }
    interleave(raw)
}
fn sample_bezier(p: &[Point], spacing: f64, strength: f64) -> Vec<Point> {
    let n = p.len();
    let support = 10_f64.min(3.5_f64.max(spacing * 0.14));
    let turns: Vec<_> = (0..n).map(|i| supported_turn(p, i, support)).collect();
    let tangents: Vec<_> = (0..n)
        .map(|i| normal(sub(p[(i + 1) % n], p[(i + n - 1) % n])))
        .collect();
    let handles: Vec<_> = (0..n)
        .map(|i| {
            distance(p[(i + n - 1) % n], p[i]).min(distance(p[i], p[(i + 1) % n]))
                * 0.24
                * (1. - turn(p[(i + n - 1) % n], p[i], p[(i + 1) % n]) / std::f64::consts::PI * 0.8)
                * strength
        })
        .collect();
    let mut dense = vec![];
    let mut mandatory = vec![0];
    for i in 0..n {
        if turns[i] >= 0.7 && i != 0 {
            mandatory.push(dense.len())
        }
        let j = (i + 1) % n;
        let chord = distance(p[i], p[j]);
        let out = if turns[i] >= 1.2 {
            normal(sub(p[j], p[i]))
        } else {
            tangents[i]
        };
        let inc = if turns[j] >= 1.2 {
            normal(sub(p[j], p[i]))
        } else {
            tangents[j]
        };
        let c1 = add(p[i], mul(out, handles[i].min(chord / 3.)));
        let c2 = sub(p[j], mul(inc, handles[j].min(chord / 3.)));
        let length = distance(p[i], c1) + distance(c1, c2) + distance(c2, p[j]);
        let count = (length / (spacing * 0.08).clamp(1.25, 3.))
            .ceil()
            .clamp(6., 128.) as usize;
        for k in 0..count {
            let t = k as f64 / count as f64;
            let u = 1. - t;
            dense.push(add(
                add(mul(p[i], u * u * u), mul(c1, 3. * u * u * t)),
                add(mul(c2, 3. * u * t * t), mul(p[j], t * t * t)),
            ));
        }
    }
    let density: Vec<_> = (0..dense.len())
        .map(|i| {
            let a = dense[(i + dense.len() - 1) % dense.len()];
            let b = dense[i];
            let c = dense[(i + 1) % dense.len()];
            let curvature = turn(a, b, c) / ((distance(a, b) + distance(b, c)) * 0.5).max(EPS);
            let target = if curvature <= 1e-7 {
                spacing
            } else {
                (8. * 0.85 / curvature).sqrt()
            };
            spacing / target.clamp(3.5_f64.max(spacing / 12.).min(spacing), spacing)
        })
        .collect();
    let mut cumulative = vec![0.];
    for i in 0..dense.len() {
        cumulative.push(
            cumulative[i]
                + distance(dense[i], dense[(i + 1) % dense.len()])
                    * (density[i] + density[(i + 1) % dense.len()])
                    * 0.5,
        );
    }
    let total = *cumulative.last().unwrap();
    if total <= EPS {
        return vec![];
    }
    let mut step = spacing;
    loop {
        let mut result = vec![];
        for (k, &i) in mandatory.iter().enumerate() {
            let j = mandatory[(k + 1) % mandatory.len()];
            let start = cumulative[i];
            let end = if j > i {
                cumulative[j]
            } else {
                total + cumulative[j]
            };
            let count =
                ((end - start) / step)
                    .ceil()
                    .max(if mandatory.len() == 1 { 3. } else { 1. }) as usize;
            for h in 0..count * 2 {
                let t = (start + (end - start) * h as f64 / (count * 2) as f64) % total;
                let index = cumulative
                    .partition_point(|v| *v <= t)
                    .saturating_sub(1)
                    .min(dense.len() - 1);
                result.push(snap(lerp(
                    dense[index],
                    dense[(index + 1) % dense.len()],
                    (t - cumulative[index]) / (cumulative[index + 1] - cumulative[index]).max(EPS),
                )));
            }
        }
        if result.len() <= 960 || mandatory.len() >= 480 {
            return result;
        }
        step *= 1.1_f64.max(result.len() as f64 / 960.);
    }
}
