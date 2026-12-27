//! Measured displacements in the Warp's parent space at a fixed set of probes.
use std::collections::BTreeMap;
use zipzi_core::{
    state::DocumentState, DeltaKeyforms, Status, Transform, Vec2, WarpBezier, WarpBezierEvaluation,
    WarpTransform,
};

pub use zipzi_contract::authoring::reports::WarpGridPreviewMetrics;
type Shape<'a> = (&'a [Vec2], Option<&'a WarpBezier>, bool);
type Key = (String, Vec<String>);
fn shapes<'a>(
    doc: &'a DocumentState,
    id: &str,
    warp: &'a WarpTransform,
) -> Result<BTreeMap<Key, Shape<'a>>, Status> {
    let mut shapes = BTreeMap::new();
    shapes.insert(
        (String::new(), vec![]),
        (warp.points.as_slice(), warp.bezier.as_ref(), true),
    );
    if let Some(binding) = doc.warp_binding(id) {
        let lattice = binding
            .track
            .properties()
            .and_then(|p| p.lattices())
            .ok_or_else(|| Status::error("INVALID_TRACK", id))?;
        let layout = zipzi_core::function::GridLayout::new(&binding.axes);
        for (index, k) in lattice.iter().enumerate() {
            let samples = layout
                .sample_ids(index)
                .ok_or_else(|| Status::error("INVALID_TRACK", id))?;
            shapes.insert(
                (binding.id.clone(), samples),
                (&k.positions, k.bezier.as_ref(), true),
            );
        }
    }
    for b in doc.blend_bindings_for_target(id) {
        let DeltaKeyforms::Warp(forms) = &b.keyforms else {
            return Err(Status::error("INVALID_TRACK", id));
        };
        for form in forms {
            shapes.insert(
                (b.id.clone(), vec![form.sample_id.clone()]),
                (&form.points, None, false),
            );
        }
    }
    Ok(shapes)
}
fn sample(w: &WarpTransform, points: &[Vec2], probes: &[f32]) -> Vec<f32> {
    let coords: Vec<_> = points.iter().flat_map(|p| [p.x, p.y]).collect();
    let mut result = vec![0.; probes.len()];
    zipzi_core::deformers::warp_points(
        w.rows as i32,
        w.columns as i32,
        w.quad,
        &coords,
        probes,
        &mut result,
        probes.len() / 2,
    );
    result
}
fn controller(t: &Transform, w: &WarpTransform, shape: Shape<'_>) -> WarpBezier {
    shape.1.cloned().unwrap_or_else(|| {
        match t.warp_authoring.as_ref().and_then(|a| a.bezier_grid) {
            Some(grid) => WarpBezier::from_lattice_grid(w.rows, w.columns, w.quad, shape.0, grid),
            None => WarpBezier::from_lattice(w.rows, w.columns, w.quad, shape.0),
        }
    })
}
fn distance(ax: f32, ay: f32, bx: f32, by: f32) -> Result<f64, Status> {
    let error = (f64::from(ax) - f64::from(bx)).hypot(f64::from(ay) - f64::from(by));
    if error.is_finite() {
        Ok(error)
    } else {
        Err(Status::error("NON_FINITE", "Warp sample is non-finite"))
    }
}
pub fn warp_grid_metrics(
    before: &DocumentState,
    after: &DocumentState,
    id: &str,
    bezier: bool,
) -> Result<WarpGridPreviewMetrics, Status> {
    let warp = |doc: &DocumentState| doc.transform(id).is_some();
    if !warp(before) || !warp(after) {
        return Err(Status::error("MISSING_WARP", id));
    }
    let a = before.transform(id).unwrap();
    let b = after.transform(id).unwrap();
    let wa = &a.warp;
    let wb = &b.warp;
    let old = shapes(before, id, wa)?;
    let new = shapes(after, id, wb)?;
    if old.keys().ne(new.keys()) {
        return Err(Status::error(
            "WARP_SHAPES_CHANGED",
            "Cannot compare different sample identities",
        ));
    }
    let mut probes = vec![0., 0., 1., 0., 0., 1., 1., 1.];
    for y in 0..17 {
        for x in 0..17 {
            probes.extend([(x as f32 + 0.5) / 17., (y as f32 + 0.5) / 17.]);
        }
    }
    let mut result = WarpGridPreviewMetrics {
        samples_per_shape: probes.len() / 2,
        shapes: old.len(),
        ..Default::default()
    };
    for (key, pa) in old {
        let pb = new[&key];
        let p = sample(wa, pa.0, &probes);
        let q = sample(wb, pb.0, &probes);
        for (x, y) in p.chunks_exact(2).zip(q.chunks_exact(2)) {
            result.maximum_sample_error = result
                .maximum_sample_error
                .max(distance(x[0], x[1], y[0], y[1])?);
        }
        if bezier && pa.2 {
            let ca = controller(a, wa, pa);
            let cb = controller(b, wb, pb);
            let mut maximum = result.maximum_controller_error.unwrap_or(0.);
            for uv in probes[8..].chunks_exact(2) {
                let x = ca.sample(uv[0], uv[1]);
                let y = cb.sample(uv[0], uv[1]);
                maximum = maximum.max(distance(x.x, x.y, y.x, y.y)?);
            }
            result.maximum_controller_error = Some(maximum);
            result.controller_shapes += 1;
            result.controller_samples_per_shape = (probes.len() - 8) / 2;
        }
    }
    Ok(result)
}
