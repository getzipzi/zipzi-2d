//! Only channels authored by a layer participate. Resolve attachments and
//! constraint targets after mixing, before generating any vertices.
use super::*;
use crate::mixing::{bone, lerp};
use zipzi_contract::function::Contribution;

#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub motion: MotionHandle,
    /// Cycle-local time. Scalar curves may interpolate through the loop tail
    /// while the skeleton holds the last authored frame.
    pub time: f32,
    pub weight: f32,
    pub mode: MixMode,
}

#[derive(Default)]
pub(crate) struct Mixed {
    pub images: HashMap<usize, usize>,
    pub source: HashMap<usize, Vec<f32>>,
    pub native: HashMap<usize, Vec<f32>>,
    pub controls: HashMap<(usize, usize), Vec<f32>>,
}

fn offsets(target: &mut Vec<f32>, values: &[f32], layer: Layer) {
    let mode = layer.mode.for_delta(Contribution::Offset);
    target.resize(values.len(), 0.);
    for (x, &y) in target.iter_mut().zip(values) {
        *x = mode.apply(*x, y, layer.weight);
    }
}

impl Workspace {
    pub(super) fn override_bones(&mut self, state: &InstanceState) {
        if let Some(values) = &self.output.controls {
            for &(i, base) in &values.scene.locals {
                for c in BoneChannel::ALL {
                    let setup = c.value(state.model.0.topology.tree.setup()[i]);
                    let current = c.value(self.locals[i]);
                    let value = c.compose(
                        c.value(base),
                        c.contribution(setup, current).unwrap_or(c.neutral()),
                    );
                    c.set(&mut self.locals[i], value);
                }
            }
            for &(i, c, v, w, mode) in &values.bones {
                let current = c.value(self.locals[i]);
                let value = c.compose(c.value(state.model.0.topology.tree.setup()[i]), v);
                c.set(&mut self.locals[i], bone(c, current, value, v, w, mode));
            }
        }
        for &(i, c, value) in &state.bones {
            c.set(&mut self.locals[i], value);
        }
    }
    fn blend(&mut self, p: &Program, layer: Layer, discrete: &mut Discrete) -> Result<(), Status> {
        let plan = &p.motions[layer.motion.index];
        let w = layer.weight;
        let time = layer.time.min(plan.duration());
        if w == 0. {
            return Ok(());
        }
        let mixed = self.mixed.as_mut().unwrap();
        for t in &plan.tracks {
            let Some(v) = curve::sample_scalar(t.initial, &t.segments, time) else {
                continue;
            };
            let i = t.target;
            match t.channel {
                Channel::Bone(c) => {
                    let x = c.value(self.locals[i]);
                    let y = c.compose(c.value(p.topology.tree.setup()[i]), v);
                    c.set(&mut self.locals[i], bone(c, x, y, v, w, layer.mode));
                }
                Channel::Constraint(c) => {
                    let Some(&base) = p.rig.constraints[i].setup.get(&c) else {
                        continue;
                    };
                    let x = self.channels[i].get(c).unwrap_or(base);
                    use ConstraintChannel::*;
                    let y = if matches!(c, BendPositive | Stretch | Compress) {
                        if w >= 0.5 {
                            v
                        } else {
                            x
                        }
                    } else {
                        lerp(x, v, w)
                    };
                    self.channels[i].set(c, Some(y));
                }
                c => {
                    let color =
                        &mut self.colors[i][SlotColorChannel::from_channel(c).unwrap() as usize];
                    *color = lerp(*color, v.clamp(0., 1.), w);
                }
            }
        }
        if w >= 0.5 {
            let d = &plan.discrete[plan.discrete.partition_point(|d| d.time <= time) - 1];
            for &i in &d.written {
                discrete.choices[i] = d.choices[i];
            }
            if d.order_written {
                discrete.orders.clone_from(&d.orders);
            }
            for (&i, k) in &plan.sequences {
                if let Some(frame) = curve::sequence_frame(p.meshes[i].images.len(), k, time) {
                    mixed.images.insert(i, frame);
                }
            }
        }
        for (&i, d) in &plan.mesh_deforms {
            if let Some((n, keys)) = &d.source {
                if crate::deformation::sample_packed_into(keys, time, *n, &mut self.source)? {
                    offsets(mixed.source.entry(i).or_default(), &self.source, layer);
                }
            }
            if let Some(keys) = &d.native {
                if p.meshes[i]
                    .deform
                    .as_ref()
                    .unwrap()
                    .sample_into(keys, time, &mut self.native)
                {
                    offsets(mixed.native.entry(i).or_default(), &self.native, layer);
                }
            }
        }
        for (&(i, j), keys) in &plan.controls {
            let n = p.rig.slots[i].members[j]
                .control()
                .unwrap()
                .deform_point_count();
            if crate::deformation::sample_packed_into(keys, time, n, &mut self.source)? {
                offsets(
                    mixed.controls.entry((i, j)).or_default(),
                    &self.source,
                    layer,
                );
            }
        }
        Ok(())
    }
}

impl Instance {
    /// A persistent local override, applied after motion mixing and before IK.
    /// Use None to release just this channel, including on IK target bones.
    pub fn set_bone(
        &mut self,
        id: &str,
        channel: BoneChannel,
        value: Option<f32>,
    ) -> Result<(), Status> {
        let i = self
            .model()
            .bones()
            .iter()
            .position(|b| b.id == id)
            .ok_or_else(|| invalid(id))?;
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid("Nonfinite bone override"));
        }
        self.state.bones.retain(|&(k, c, _)| k != i || c != channel);
        if let Some(v) = value {
            self.state.bones.push((i, channel, v));
        }
        Ok(())
    }
    pub fn sample_layers(&mut self, layers: &[Layer]) -> Result<RenderFrameView<'_>, Status> {
        self.evaluate_layers(layers, None, true)?;
        self.events.clear();
        self.state.elapsed = None;
        self.state.physics = None;
        Ok(self.frame())
    }
    pub(super) fn evaluate_layers(
        &mut self,
        layers: &[Layer],
        mut history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        let model = &self.state.model;
        for layer in layers {
            if !(0. ..=model.plan(layer.motion)?.playback_period()).contains(&layer.time)
                || !(0. ..=1.).contains(&layer.weight)
            {
                return Err(invalid("Invalid layer weight or time"));
            }
        }
        let p = &model.0;
        let skins = self.state.skins.as_deref().unwrap_or(&p.topology.setup);
        let w = &mut self.workspace;
        let owned;
        let (plan, time, layout) = if let [Layer {
            motion,
            time,
            weight: 1.,
            mode: MixMode::Override,
        }] = layers
        {
            let plan = p.motions[motion.index].as_ref();
            let time = time.min(plan.duration());
            let d = &plan.discrete[plan.discrete.partition_point(|d| d.time <= time) - 1];
            w.mixed = None;
            w.sample(p, plan, time);
            let layout = if self.state.skins.is_none() && self.state.overrides.is_empty() {
                &d.layout
            } else {
                owned = p.layout(d, skins, &self.state.overrides)?;
                &owned
            };
            (plan, time, layout)
        } else {
            let rest = &p.rest.discrete[0];
            let mut discrete = Discrete {
                time: 0.,
                written: vec![],
                order_written: false,
                choices: rest.choices.clone(),
                orders: rest.orders.clone(),
                layout: Default::default(),
            };
            w.sample(p, &p.rest, 0.);
            w.colors.clone_from(&p.topology.colors);
            w.mixed = Some(Default::default());
            for &layer in layers {
                w.blend(p, layer, &mut discrete)?;
            }
            owned = p.layout(&discrete, skins, &self.state.overrides)?;
            (&p.rest, 0., &owned)
        };
        if let Some(c) = &p.controls {
            w.output
                .controls
                .get_or_insert_with(Default::default)
                .evaluate(
                    p,
                    c,
                    &self.state.inputs,
                    layers,
                    history.as_deref_mut().map(History::control_state),
                )?;
        }
        w.override_bones(&self.state);
        w.solve(p, plan, layout, skins, &self.active, time, history)?;
        if publish {
            w.draw(p, plan, layout, time)?;
            std::mem::swap(&mut self.published, &mut w.output);
            self.state.layers.clear();
            self.state.layers.extend_from_slice(layers);
            self.state.time = layers.last().map_or(0., |l| l.time);
            self.state.motion = layers.last().map(|l| l.motion);
            self.custom = None;
        }
        Ok(())
    }
}
