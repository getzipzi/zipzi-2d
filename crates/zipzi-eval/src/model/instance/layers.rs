//! Only channels authored by a layer participate. Resolve attachments and
//! constraint targets after mixing, before generating any vertices.
use super::*;
use crate::mixing::Blend;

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

impl Workspace {
    pub(super) fn override_bones(&mut self, state: &InstanceState) {
        if let Some(values) = &self.output.controls {
            // Authored constraint keys, including zero, take precedence.
            for &(i, ch, value) in values.character.constraints.iter().rev() {
                if self.channels[i].get(ch).is_none() {
                    self.channels[i].set(ch, Some(value));
                }
            }
            for &(i, ch, value) in values.character.colors.iter().rev() {
                let j = ch as usize;
                self.colors[i][j] = crate::function::character_color(
                    state.model.0.topology.colors[i][j],
                    self.colors[i][j],
                    value,
                    self.color_weights[i][j],
                );
                // Only the last active character writer participates.
                self.color_weights[i][j] = 1.;
            }
        }
    }
    fn blend(
        &mut self,
        p: &Program,
        ordinal: usize,
        layer: Layer,
        policy: Option<&controls::LayerPolicy>,
        discrete: &mut Discrete,
    ) -> Result<(), Status> {
        let plan = &p.motions[layer.motion.index];
        let mix = Blend {
            weight: layer.weight,
            mode: layer.mode,
        };
        let time = layer.time.min(plan.duration());
        let overrides = &plan.input.bone_fades;
        if mix.weight == 0. && overrides.is_empty() {
            return Ok(());
        }
        let mixed = self.mixed.as_mut().unwrap();
        let calls = self
            .output
            .controls
            .as_ref()
            .and_then(|v| v.layer_calls.get(ordinal));
        for (channel, i, v) in plan.samples(time, calls) {
            match channel {
                Channel::Bone(c) => {
                    let x = c.value(self.locals[i]);
                    let base = self
                        .output
                        .controls
                        .as_ref()
                        .and_then(|a| a.scene.local_base(i))
                        .unwrap_or(p.topology.tree.setup()[i]);
                    let y = c.compose(c.value(base), v);
                    let weight =
                        policy.map_or(mix.weight, |p| p.fade.bone(overrides, i, c, mix.weight));
                    if weight == 0. {
                        continue;
                    }
                    let blend = Blend { weight, ..mix };
                    c.set(&mut self.locals[i], blend.bone(c, x, y, v));
                    if p.rig.bones[i].inherit == crate::Inherit::Direction
                        || c.appearance().is_some()
                    {
                        self.direct_bones.push(i);
                    }
                }
                _ if mix.weight == 0. => continue,
                Channel::Constraint(c) => {
                    let Some(&base) = p.rig.constraints[i].setup.get(&c) else {
                        continue;
                    };
                    let x = self.channels[i].get(c).unwrap_or(base);
                    let y = mix.constraint(c, x, v);
                    self.channels[i].set(c, Some(y));
                }
                c => {
                    let color =
                        &mut self.colors[i][SlotColorChannel::from_channel(c).unwrap() as usize];
                    *color = mix.scalar(*color, v.clamp(0., 1.));
                    if let Some(weights) = self.color_weights.get_mut(i) {
                        let w = &mut weights[SlotColorChannel::from_channel(c).unwrap() as usize];
                        *w = mix.scalar(*w, 1.);
                    }
                }
            }
        }
        if mix.weight == 0. {
            return Ok(());
        }
        if mix.weight >= policy.map_or(0.5, |p| p.attachments) {
            let d = &plan.discrete[plan.discrete.partition_point(|d| d.time <= time) - 1];
            for &i in &d.written {
                discrete.choices[i] = d.choices[i];
                discrete.written.push(i);
            }
            if d.order_written {
                discrete.orders.clone_from(&d.orders);
            }
            for (&i, (len, k)) in &plan.sequences {
                if let Some(frame) = curve::sequence_frame(*len, k, time) {
                    mixed.images.insert(i, frame);
                }
            }
            if let Some(calls) = calls {
                for &(slot, choice) in &calls.attachments {
                    discrete.written.push(slot);
                    discrete.choices[slot] = choice;
                }
                mixed.images.extend(calls.images.iter().copied());
                if calls.order_written {
                    calls.replace_order(p, &mut discrete.orders);
                }
            }
        }
        use calls::Offset;
        let written = |k| calls.is_some_and(|writes| writes.offset(k).is_some());
        for (&i, d) in &plan.mesh_deforms {
            if let Some((n, source)) = &d.source {
                if !written(Offset::Source(i)) && source.sample_into(time, *n, &mut self.source)? {
                    mix.offsets(mixed.source.entry(i).or_default(), &self.source);
                }
            }
            if let Some((bound, keys)) = &d.native {
                if !written(Offset::Native(i)) && bound.sample_into(keys, time, &mut self.native) {
                    mix.offsets(mixed.native.entry(i).or_default(), &self.native);
                }
            }
        }
        for (&(i, j), (n, source)) in &plan.controls {
            if !written(Offset::Control(i, j)) && source.sample_into(time, *n, &mut self.source)? {
                mix.offsets(mixed.controls.entry((i, j)).or_default(), &self.source);
            }
        }
        if let Some(writes) = calls {
            for (key, offsets) in writes.offsets() {
                let target = match key {
                    Offset::Control(i, j) => mixed.controls.entry((i, j)).or_default(),
                    Offset::Source(i) => mixed.source.entry(i).or_default(),
                    Offset::Native(i) => mixed.native.entry(i).or_default(),
                };
                mix.offsets(target, offsets);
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
        history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        let model = &self.state.model;
        for (ordinal, layer) in layers.iter().enumerate() {
            let motion = model.plan(layer.motion)?;
            let looping = self
                .state
                .inputs
                .fades
                .get(ordinal)
                .map_or(motion.looping(), |f| f.looping);
            if !(0. ..=motion.period(looping)).contains(&layer.time)
                || !(0. ..=1.).contains(&layer.weight)
            {
                return Err(invalid("Invalid layer weight or time"));
            }
        }
        self.evaluate_frame(layers, None, history, publish)
    }

    /// A selected clip owns its local time and cached layout. Mixed playback
    /// supplies layer-local clocks and can reuse the same single-clip path.
    pub(super) fn evaluate_frame(
        &mut self,
        layers: &[Layer],
        local: Option<f32>,
        history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        use crate::executor::{frame, Output};
        let output = if publish {
            Output::Display
        } else {
            Output::History
        };
        frame(
            &mut (self, history),
            output,
            |(actor, history)| {
                let p = &actor.state.model.0;
                let w = &mut actor.workspace;
                if let Some(c) = &p.controls {
                    let values = w.output.controls.get_or_insert_with(Default::default);
                    if actor.observe && publish {
                        values.writes.get_or_insert_with(Default::default);
                    } else {
                        values.writes = None;
                    }
                    values.evaluate(
                        p,
                        c,
                        &actor.state.inputs,
                        layers,
                        history.as_deref_mut().map(History::control_state),
                    )?;
                }

                Ok(())
            },
            |(actor, history), draw| actor.solve_frame(layers, local, history.as_deref_mut(), draw),
            |(actor, _)| {
                std::mem::swap(&mut actor.published, &mut actor.workspace.output);
                actor.state.layers.clear();
                if let Some(time) = local {
                    actor.state.time = time.min(actor.state.plan().duration());
                    return;
                }
                actor.state.layers.extend_from_slice(layers);
                actor.state.time = layers.last().map_or(0., |l| l.time);
                actor.state.motion = layers.last().map(|l| l.motion);
                actor.custom = None;
            },
        )
    }
    fn solve_frame(
        &mut self,
        layers: &[Layer],
        local: Option<f32>,
        mut history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        let p = &self.state.model.0;
        let skins = self.state.skins.as_deref().unwrap_or(&p.topology.setup);
        let w = &mut self.workspace;
        let blended;
        let direct = if let Some(time) = local {
            Some((self.state.plan(), time))
        } else if let [Layer {
            motion,
            time,
            weight: 1.,
            mode: MixMode::Override,
        }] = layers
        {
            let plan = p.motions[motion.index].as_ref();
            (plan.input.bone_fades.is_empty() || self.state.inputs.fades.is_empty())
                .then_some((plan, *time))
        } else {
            None
        };
        let (plan, time, d, index) = if let Some((plan, time)) = direct {
            let time = time.min(plan.duration());
            let index = plan.discrete.partition_point(|d| d.time <= time) - 1;
            w.mixed = None;
            w.sample(p, plan, time);
            (plan, time, &plan.discrete[index], index)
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
            for (ordinal, &layer) in layers.iter().enumerate() {
                let policy = self.state.inputs.fades.get(ordinal);
                w.blend(p, ordinal, layer, policy, &mut discrete)?;
            }
            blended = discrete;
            (&p.rest, 0., &blended, 0)
        };
        let owned;
        let layout = if let Some(discrete) = w.character_discrete(p, d) {
            owned = p.layout(&discrete, skins, &self.state.overrides, None)?;
            &owned
        } else if w.mixed.is_none() && self.state.skins.is_none() && self.state.overrides.is_empty()
        {
            &d.layout
        } else if local.is_some() {
            if self.custom.as_ref().is_none_or(|v| v.0 != index) {
                self.custom = Some((
                    index,
                    p.layout(d, skins, &self.state.overrides, Some(&plan.tracks))?,
                ));
            }
            &self.custom.as_ref().unwrap().1
        } else {
            owned = p.layout(
                d,
                skins,
                &self.state.overrides,
                w.mixed.is_none().then_some(&plan.tracks),
            )?;
            &owned
        };
        w.finish_direct_bones(p);
        w.override_bones(&self.state);
        if let (Some(c), Some(v)) = (&p.controls, &w.output.controls) {
            v.scene.finish_bones(c, p, &mut w.locals);
            v.scene.anchor(c, &p.rig, &mut w.locals)?;
        }
        // Manual channels override the complete driven pose, including surface motion.
        for &(i, c, value) in &self.state.bones {
            c.set(&mut w.locals[i], value);
        }
        w.solve(
            p,
            plan,
            layout,
            skins,
            &self.active,
            time,
            history.as_deref_mut(),
        )?;
        w.output.springs.clear();
        if let Some(h) = history.filter(|_| self.observe && publish) {
            w.output.springs.clone_from(&h.offsets);
        }
        if publish {
            w.capture_pose(p, plan, layout, skins, time)?;
            w.draw(p, plan, layout, time)?;
        }
        Ok(())
    }
}
