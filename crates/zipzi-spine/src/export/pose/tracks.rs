use super::*;

// Spine's two columns have independent lengths and angles. Encoding the second
// angle as shear preserves non-orthogonal and mirrored solved matrices.
pub(super) type Transform = [f64; 6];
pub(super) fn transform(w: &BoneWorld) -> Transform {
    let [x, y] = w.origin;
    let [a, c] = w.x_axis;
    let [b, d] = w.y_axis;
    let r = c.atan2(a).to_degrees();
    [
        x,
        y,
        r,
        a.hypot(c),
        b.hypot(d),
        wrap(d.atan2(b).to_degrees() - 90. - r),
    ]
}
fn wrap(angle: f64) -> f64 {
    (angle + 180.).rem_euclid(360.) - 180.
}

// Split a linear segment at its largest error until every sampled point fits.
fn reduce(times: &[f32], v: &[f64], epsilon: f64) -> Vec<usize> {
    let last = v.len() - 1;
    if v.iter().all(|x| (x - v[0]).abs() <= epsilon) {
        return vec![0];
    }
    let mut keep = vec![0, last];
    let mut stack = vec![(0, last)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let slope = (v[hi] - v[lo]) / f64::from(times[hi] - times[lo]);
        let mut worst = epsilon;
        let mut split = None;
        for i in lo + 1..hi {
            let error = (v[i] - v[lo] - slope * f64::from(times[i] - times[lo])).abs();
            if error > worst {
                worst = error;
                split = Some(i);
            }
        }
        if let Some(i) = split {
            keep.push(i);
            stack.extend([(lo, i), (i, hi)]);
        }
    }
    keep.sort_unstable();
    keep
}

pub(super) fn write(
    out: &mut Value,
    name: &str,
    setup: Transform,
    times: &[f32],
    keys: Vec<Transform>,
) {
    for (ch, field) in [
        "translatex",
        "translatey",
        "rotate",
        "scalex",
        "scaley",
        "sheary",
    ]
    .iter()
    .enumerate()
    {
        let scale = matches!(ch, 3 | 4);
        let mut prev = 0.;
        let values: Vec<f64> = keys
            .iter()
            .map(|p| {
                let delta = p[ch] - setup[ch];
                let v = match ch {
                    2 | 5 => prev + wrap(delta - prev),
                    3 | 4 => p[ch] / setup[ch],
                    _ => delta,
                };
                prev = v;
                v
            })
            .collect();
        let epsilon = match ch {
            0 | 1 => 0.002,
            2 | 5 => 0.0001,
            _ => 0.000002,
        };
        if values
            .iter()
            .all(|v| (v - if scale { 1. } else { 0. }).abs() <= epsilon)
        {
            continue;
        }
        let samples = reduce(times, &values, epsilon);
        out["bones"][name][*field] = Value::Array(
            samples
                .into_iter()
                .map(|i| json!({"time":times[i],"value":values[i] as f32}))
                .collect(),
        );
    }
}
