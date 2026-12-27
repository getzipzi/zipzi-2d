//! A read-only common Cartesian layout for one Cubism deformer. The source
//! columns stay in their own definitions. Export only projects row indices.
use crate::model_validation::conversion::ConversionLimits;
use crate::{
    skeleton::BoneLocal, state::DocumentState, Appearance, BindingAxis, ShapeSamples, Status, Vec2,
};

pub struct ShapeLayout<'a> {
    pub binding: Option<&'a str>,
    pub axes: Vec<&'a BindingAxis>,
    pub count: usize,
    groups: Vec<Group<'a>>,
}
struct Group<'a> {
    samples: &'a ShapeSamples,
    /// (output stride, length, source stride) for each source axis.
    strides: Vec<(usize, usize, usize)>,
}
impl Group<'_> {
    fn slot(&self, i: usize) -> usize {
        self.strides
            .iter()
            .map(|&(out, n, src)| ((i / out) % n) * src)
            .sum()
    }
}

impl<'a> ShapeLayout<'a> {
    pub fn prepare(doc: &'a DocumentState, id: &str) -> Result<Self, Status> {
        let mut plan = Self {
            binding: None,
            axes: Vec::new(),
            count: 1,
            groups: Vec::new(),
        };
        let mut tables = doc
            .bindings_for_scene(id)
            .filter(|b| b.track.properties().is_some())
            .collect::<Vec<_>>();
        tables.sort_by_key(|b| !b.track.properties().unwrap().domain);
        let limits = ConversionLimits::default();
        let mut domain = 0;
        for b in tables {
            let samples = b.track.properties().unwrap();
            let fields = || samples.ports.keys().cloned().collect::<Vec<_>>().join(", ");
            plan.binding.get_or_insert(&b.id);
            let mut strides = Vec::new();
            let mut source = 1usize;
            if b.axes.is_empty() {
                return Err(Status::error(
                    "ZERO_AXIS_BINDING",
                    format!("{id} / {}", b.id),
                ));
            }
            for axis in &b.axes {
                let parameter = &axis.parameter_id;
                let conflict = |why: &str| {
                    Status::error(
                        "CUBISM_SHAPE_DOMAIN",
                        format!("{id} / {} [{}] / {parameter}: {why}", b.id, fields()),
                    )
                };
                let p = doc
                    .parameter(parameter)
                    .ok_or_else(|| conflict("unassigned axis"))?;
                let n = axis.keys.len();
                if n == 0 {
                    return Err(conflict("empty axis"));
                }
                let index = if let Some(i) =
                    plan.axes.iter().position(|a| a.parameter_id == *parameter)
                {
                    // An extra breakpoint can change snapping and discrete reflection
                    // anywhere in its epsilon band. Never infer equivalent samples.
                    if plan.axes[i].keys != axis.keys {
                        return Err(conflict(
                            "different key positions or interpolation intervals",
                        ));
                    }
                    i
                } else {
                    if plan.axes.len() >= 16 {
                        return Err(conflict("more than 16 joint axes"));
                    }
                    if !samples.domain {
                        let eps = 0.1f32.powi(p.decimal_places);
                        if [p.minimum, p.maximum].into_iter().any(|v| {
                            zipzi_eval::keyforms::find_key_segment(v, &axis.keys, eps, eps * 1.5)
                                .is_outside
                        }) {
                            return Err(conflict("additional axis would narrow the enabled range"));
                        }
                    }
                    plan.count = plan
                        .count
                        .checked_mul(n)
                        .filter(|v| *v <= limits.max_sample_combinations)
                        .ok_or_else(|| conflict("joint sample budget exceeded"))?;
                    plan.axes.push(axis);
                    plan.axes.len() - 1
                };
                let stride = plan.axes[..index].iter().map(|a| a.keys.len()).product();
                strides.push((stride, n, source));
                source = source
                    .checked_mul(n)
                    .ok_or_else(|| conflict("invalid sample count"))?;
            }
            if samples.domain {
                domain += 1;
            }
            if !samples.ports.is_empty() {
                if source != samples.len() {
                    return Err(Status::error("INVALID_SAMPLE_COUNT", &b.id));
                }
                plan.groups.push(Group { samples, strides });
            }
        }
        if domain > 1 {
            return Err(Status::error(
                "CUBISM_SHAPE_DOMAIN",
                format!("{id}: multiple enabled ranges"),
            ));
        }
        let rows = plan.count.max(1usize << plan.axes.len());
        let width = doc
            .transform(id)
            .map_or(64, |w| 64 + w.warp.points.len() * 8);
        limits.check_conversion(rows, rows.saturating_mul(width))?;
        Ok(plan)
    }
    pub(super) fn location(&self, index: usize) -> String {
        let mut slot = index;
        let position = self
            .axes
            .iter()
            .map(|axis| {
                let n = axis.keys.len();
                let value = axis.keys[slot % n];
                slot /= n;
                format!("{}={value}", axis.parameter_id)
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("samples[{index}] ({position})")
    }

    pub fn bone(&self, k: usize, mut pose: BoneLocal) -> Result<BoneLocal, Status> {
        for g in &self.groups {
            pose = g.samples.bone_local(g.slot(k), pose)?;
        }
        Ok(pose)
    }
    pub fn warp(
        &self,
        k: usize,
        mut positions: &'a [Vec2],
        mut appearance: Appearance,
    ) -> (&'a [Vec2], Appearance) {
        for g in &self.groups {
            let slot = g.slot(k);
            if let Some(rows) = g.samples.lattices() {
                positions = &rows[slot].positions;
            }
            appearance = g.samples.appearance(slot, appearance);
        }
        (positions, appearance)
    }
}
