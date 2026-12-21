//! Bind typed outputs to slots, geometry and draw items. Sample each mapped
//! coordinate in its own layer. A missing key leaves earlier writes intact.
use super::*;
use zipzi_contract::function::{playback::Track, StepTarget, StepValue};

pub(crate) struct Bindings<'a> {
    pub character: bool,
    pub parts: &'a HashMap<String, usize>,
    pub input: &'a ControlInput,
    pub targets: Option<&'a GeometryTargets>,
    pub topology: &'a Topology,
    pub rig: &'a Skeleton,
    pub geometry: &'a [MeshInput],
    pub groups: &'a [Vec<DrawingItem>],
    pub meshes: &'a HashMap<String, usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Offset {
    Control(usize, usize),
    Source(usize),
    Native(usize),
}

pub(crate) enum Bound {
    Warp,
    Source(usize, Vec<Offset>),
    Native(usize, Arc<BoundDeform>),
    DrawOrder(Vec<Vec<(usize, i32)>>),
    Attachment(usize, Vec<Option<usize>>),
    Sequence(usize, Vec<usize>),
    Order(usize),
}

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Parameter(usize),
    Part(usize),
    Mesh(usize, zipzi_contract::document::MeshAppearanceChannel),
    Scene,
    Warp,
}

#[derive(Clone, Default)]
pub(crate) struct Writes {
    pub motion: Option<usize>,
    pub ports: Vec<Option<f32>>,
    pub scalars: Vec<(Channel, usize, f32)>,
    pub controls: Vec<(usize, Control, f32, f32)>,
    pub effects: [Option<f32>; 2],
    pub attachments: Vec<(usize, Option<usize>)>,
    pub images: Vec<(usize, usize)>,
    pub priorities: Vec<(usize, i32)>,
    pub order_written: bool,
    offsets: HashMap<Offset, Vec<f32>>,
}
impl Writes {
    pub(super) fn replace_order(&self, p: &Program, orders: &mut Vec<DrawPriority>) {
        // An explicit empty key returns all priorities to character/setup.
        orders.clone_from(&p.rest.discrete[0].orders);
        for &(i, value) in &self.priorities {
            orders[i] = DrawPriority::Authored(value);
        }
    }
    pub fn scalar(&mut self, channel: Channel, target: usize, value: f32) {
        if let Some((_, _, prior)) = self
            .scalars
            .iter_mut()
            .find(|(c, i, _)| *c == channel && *i == target)
        {
            *prior = value;
        } else {
            self.scalars.push((channel, target, value));
        }
    }
    pub fn offset(&self, key: Offset) -> Option<&[f32]> {
        self.offsets
            .get(&key)
            .filter(|v| !v.is_empty())
            .map(Vec::as_slice)
    }
    pub fn offsets(&self) -> impl Iterator<Item = (Offset, &[f32])> {
        self.offsets
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(&k, v)| (k, v.as_slice()))
    }
    pub fn image(&self, index: usize) -> Option<usize> {
        self.images
            .iter()
            .rev()
            .find(|(i, _)| *i == index)
            .map(|v| v.1)
    }
    pub fn clear(&mut self) {
        self.motion = None;
        self.ports.clear();
        self.scalars.clear();
        self.controls.clear();
        self.effects = [None; 2];
        self.attachments.clear();
        self.images.clear();
        self.priorities.clear();
        self.order_written = false;
        self.offsets.values_mut().for_each(Vec::clear);
    }
}

pub(super) fn validate_warp(
    id: &str,
    w: &zipzi_contract::model::WarpTransform,
    keys: &[WarpKey],
) -> Result<(), Status> {
    if keys.iter().any(|k| {
        k.rows != w.rows
            || k.columns != w.columns
            || k.offsets.len() != w.points.len()
            || !k.time.is_finite()
            || !crate::geometry::validate_positions(&k.offsets).is_ok()
    }) || keys.windows(2).any(|k| k[0].time >= k[1].time)
    {
        return Err(invalid(id));
    }
    Ok(())
}

impl Bindings<'_> {
    fn sequence(&self, mesh: &str) -> Result<Bound, Status> {
        let &i = self.meshes.get(mesh).ok_or_else(|| invalid(mesh))?;
        let source = self.topology.mesh_members[i]
            .and_then(|(s, m)| self.rig.slots[s].members[m].timeline_source())
            .unwrap_or(mesh);
        let &index = self.meshes.get(source).ok_or_else(|| invalid(source))?;
        let count = self.geometry[index]
            .mesh
            .sequence
            .as_ref()
            .map_or(0, |table| table.frames.len());
        if count == 0 {
            return Err(invalid(source));
        }
        let images = self
            .targets
            .ok_or_else(|| invalid(mesh))?
            .drawables(source)?
            .collect();
        Ok(Bound::Sequence(count, images))
    }
    pub fn bind(&self, id: &str, track: &Track) -> Result<Bound, Status> {
        let slot = |s: &str| {
            self.topology
                .slot_indices
                .get(s)
                .copied()
                .ok_or_else(|| invalid(s))
        };
        let order = |member| {
            self.groups
                .iter()
                .flatten()
                .position(|item| item.member == member)
                .ok_or_else(|| invalid(id))
        };
        match track {
            Track::Warp { deformer, keys } if !self.character => {
                let warp = self
                    .input
                    .transforms
                    .iter()
                    .find(|t| t.id == *deformer)
                    .and_then(|t| t.warp())
                    .ok_or_else(|| invalid(deformer))?;
                validate_warp(deformer, warp, keys)?;
                Ok(Bound::Warp)
            }
            Track::Source { .. } | Track::Native { .. } if !self.character => self
                .targets
                .ok_or_else(|| invalid(id))?
                .bind_call(track, self.geometry),
            Track::DrawOrder { keys } if !self.character => {
                if !prepare::sorted(keys, |k| k.time) {
                    return Err(invalid(id));
                }
                let mut rows = Vec::new();
                for key in keys.iter() {
                    let mut row = Vec::new();
                    for (s, &value) in &key.values {
                        row.push((order(Member::Slot(slot(s)?))?, value));
                    }
                    for (m, &value) in &key.mesh_values {
                        row.push((
                            order(Member::Mesh(*self.meshes.get(m).ok_or_else(|| invalid(m))?))?,
                            value,
                        ));
                    }
                    rows.push(row);
                }
                Ok(Bound::DrawOrder(rows))
            }
            Track::Warp { .. }
            | Track::Source { .. }
            | Track::Native { .. }
            | Track::DrawOrder { .. } => Err(invalid(id)),
            Track::Steps { target, track } => {
                if !self.character {
                    return Err(invalid(id));
                }
                if !prepare::sorted(&track.keys, |k| k.coordinate) {
                    return Err(invalid(id));
                }
                let mut bound = match target {
                    StepTarget::Attachment { slot: s } => Bound::Attachment(slot(s)?, vec![]),
                    StepTarget::SlotOrder { slot: s } => {
                        Bound::Order(order(Member::Slot(slot(s)?))?)
                    }
                    StepTarget::MeshOrder { mesh } => Bound::Order(order(Member::Mesh(
                        *self.meshes.get(mesh).ok_or_else(|| invalid(mesh))?,
                    ))?),
                    StepTarget::Sequence { mesh } => self.sequence(mesh)?,
                };
                for key in &track.keys {
                    match (&mut bound, &key.value) {
                        (
                            Bound::Attachment(_, choices),
                            StepValue::Attachment { placeholder_id },
                        ) => choices.push(
                            self.topology
                                .attachment(target.object(), placeholder_id.as_deref())?
                                .1,
                        ),
                        (Bound::Sequence(len, _), StepValue::Sequence { frame })
                            if *frame < *len =>
                        {
                            ()
                        }
                        (Bound::Order(_), StepValue::Order { .. }) => (),
                        _ => return Err(invalid(&key.id)),
                    }
                }
                Ok(bound)
            }
            Track::Attachment { slot: s, keys } => {
                if !prepare::sorted(keys, |k| k.time) {
                    return Err(invalid(id));
                }
                let choices = keys
                    .iter()
                    .map(|k| Ok(self.topology.attachment(s, k.placeholder_id.as_deref())?.1))
                    .collect::<Result<_, Status>>()?;
                Ok(Bound::Attachment(slot(s)?, choices))
            }
            Track::Sequence { mesh, keys } => {
                let bound = self.sequence(mesh)?;
                let Bound::Sequence(count, _) = &bound else {
                    unreachable!()
                };
                if !prepare::sorted(keys, |k| k.time)
                    || keys.iter().any(|key| {
                        (key.mode == SequenceMode::Hold && key.index >= *count)
                            || !key.delay.is_finite()
                            || key.delay < 0.
                            || (key.mode != SequenceMode::Hold && key.delay == 0.)
                    })
                {
                    return Err(invalid(id));
                }
                Ok(bound)
            }
        }
    }
}

impl Bound {
    pub fn sample(
        &self,
        index: usize,
        track: &Track,
        x: f32,
        out: &mut Writes,
    ) -> Result<(), Status> {
        match (track, self) {
            (Track::Warp { .. }, Self::Warp) => out.controls.push((index, Control::Warp, x, 1.)),
            (Track::Source { keys, .. }, Self::Source(n, targets)) => {
                if keys.first().is_some_and(|key| x >= key.time) {
                    let (&first, rest) = targets.split_first().expect("bound source has a target");
                    crate::deformation::sample_packed_into(
                        keys,
                        x,
                        *n,
                        out.offsets.entry(first).or_default(),
                    )?;
                    for &target in rest {
                        let mut row = out.offsets.remove(&target).unwrap_or_default();
                        row.clone_from(&out.offsets[&first]);
                        out.offsets.insert(target, row);
                    }
                }
            }
            (Track::Native { keys, .. }, Self::Native(i, binding)) => {
                if keys.first().is_some_and(|key| x >= key.time) {
                    binding.sample_into(
                        keys,
                        x,
                        out.offsets.entry(Offset::Native(*i)).or_default(),
                    );
                }
            }
            (Track::DrawOrder { keys }, Self::DrawOrder(rows)) => {
                if let Some(i) = curve::at(keys, x, |k| k.time) {
                    out.order_written = true;
                    out.priorities.clone_from(&rows[i]);
                }
            }
            (Track::Steps { track, .. }, bound) => {
                let Some(i) = track.sample_index(x) else {
                    return Ok(());
                };
                match (bound, &track.keys[i].value) {
                    (Self::Order(slot), StepValue::Order { value }) => {
                        out.priorities.push((*slot, *value))
                    }
                    (Self::Attachment(slot, choices), _) => {
                        out.attachments.push((*slot, choices[i]))
                    }
                    (Self::Sequence(_, targets), StepValue::Sequence { frame }) => {
                        out.images.extend(targets.iter().map(|&i| (i, *frame)))
                    }
                    _ => unreachable!(),
                }
            }
            (Track::Attachment { keys, .. }, Self::Attachment(slot, choices)) => {
                if let Some(i) = curve::at(keys, x, |k| k.time) {
                    out.attachments.push((*slot, choices[i]));
                }
            }
            (Track::Sequence { keys, .. }, Self::Sequence(len, targets)) => {
                if let Some(frame) = curve::sequence_frame(*len, keys, x) {
                    out.images.extend(targets.iter().map(|&i| (i, frame)));
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
