//! Weight edits retain authored bind points and pick vertices in the displayed pose.
use super::{
    gesture::{Gesture, Press},
    region::SelectionRegion,
    *,
};
use anyhow::{Result, anyhow, ensure};
use std::collections::{HashMap, HashSet};
use zipzi_core::skeleton::{
    BoneInfluence, BoneWorld, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneWeightMode {
    #[default]
    Direct,
    Add,
    Remove,
    Replace,
}

impl BoneWeightMode {
    fn with_alt(self, held: bool) -> Self {
        match (self, held) {
            (Self::Add, true) => Self::Remove,
            (Self::Remove, true) => Self::Add,
            _ => self,
        }
    }
}

pub struct BoneWeightControls {
    pub bones: Vec<(String, String)>,
    pub colors: HashMap<String, u32>,
    pub active: String,
    pub mode: BoneWeightMode,
    pub selected: usize,
    pub uniform: Option<f32>,
}

#[derive(Debug)]
pub(crate) struct BindSelection {
    pub mesh: String,
    pub chosen: Vec<String>,
    pub available: HashSet<String>,
    pub bound: HashSet<String>,
    version: zipzi_sdk::Version,
}

impl BindSelection {
    pub(super) fn current(&self, document: &Document) -> bool {
        self.version == document.session.version()
            && selected_mesh(document).is_some_and(|m| m.id == self.mesh)
    }
}

fn selected_mesh(document: &Document) -> Option<&ObjectRef> {
    match document.context().selections.as_slice() {
        [mesh] if mesh.kind == ObjectKind::Mesh => Some(mesh),
        _ => None,
    }
}

fn bone_weight(vertex: &MeshSkinVertex, bone: &str) -> f32 {
    vertex
        .influences
        .iter()
        .filter(|i| i.bind.bone_id == bone)
        .map(|i| i.bind.weight)
        .sum()
}

fn add_influence(vertex: &mut MeshSkinVertex, bone: &str, local: zipzi_core::Vec2) -> Result<()> {
    let highest = vertex.influences.iter().map(|i| i.id).max().unwrap_or(0);
    let id = match highest.checked_add(1) {
        Some(id) => id,
        None => {
            let used: HashSet<_> = vertex.influences.iter().map(|i| i.id).collect();
            (0..=u32::MAX)
                .find(|id| !used.contains(id))
                .ok_or_else(|| anyhow!("No free influence ID"))?
        }
    };
    vertex.influences.push(MeshSkinInfluence {
        id,
        bind: BoneInfluence {
            bone_id: bone.to_owned(),
            local,
            weight: 0.,
        },
    });
    Ok(())
}

// Picking a previously unbound bone in the hierarchy binds it on the first
// stroke. Give every vertex a bind point so later strokes use the same pose.
fn bind_unbound_bone(
    skin: &mut MeshSkinning,
    bone: &str,
    worlds: &HashMap<String, BoneWorld>,
) -> Result<()> {
    for vertex in skin.vertices.iter_mut() {
        let point = zipzi_core::skeleton::skin_vertex(
            vertex
                .influences
                .iter()
                .map(|i| (&worlds[&i.bind.bone_id], i.bind.local, i.bind.weight)),
        );
        let [x, y] = worlds[bone]
            .inverse_point([point.x.into(), point.y.into()])
            .ok_or_else(|| anyhow!("Cannot bind to a singular bone transform"))?;
        add_influence(vertex, bone, zipzi_core::Vec2::new(x as f32, y as f32))?;
    }
    Ok(())
}

fn assign_weight(vertex: &mut MeshSkinVertex, bone: &str, target: f32) -> Result<()> {
    let old = bone_weight(vertex, bone);
    let other: f32 = vertex
        .influences
        .iter()
        .filter(|i| i.bind.bone_id != bone)
        .map(|i| i.bind.weight)
        .sum();
    let target = target.clamp(0., 1.);
    // With no other positive influence there is nowhere to transfer a reduction.
    if other == 0. && target < 1. {
        return Ok(());
    }
    if target == old {
        return Ok(());
    }
    let first = vertex
        .influences
        .iter()
        .position(|i| i.bind.bone_id == bone);
    if first.is_none() && target > 0. {
        // A sparse mesh can reference this bone without storing a local
        // position at this vertex. Its first positive weight uses the bone origin.
        add_influence(vertex, bone, zipzi_core::Vec2::default())?;
    }
    let first = first.unwrap_or(vertex.influences.len() - 1);
    for (index, i) in vertex.influences.iter_mut().enumerate() {
        i.bind.weight = if i.bind.bone_id == bone {
            if old > 0. {
                (i.bind.weight / old) * target
            } else if index == first {
                target
            } else {
                0.
            }
        } else if other > 0. {
            (i.bind.weight / other) * (1. - target)
        } else {
            0.
        };
    }
    Ok(())
}

impl ToolController {
    pub(crate) fn start_binding(&mut self, document: &Document) -> Result<()> {
        let object = selected_mesh(document).ok_or_else(|| anyhow!("Select a mesh"))?;
        document.ensure_editable(std::slice::from_ref(object))?;
        let model = document.model();
        let mesh = model
            .mesh(&object.id)
            .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
        let available: HashSet<_> = model
            .bone_order()
            .iter()
            .filter(|id| {
                model
                    .bone_record(id)
                    .is_some_and(|b| b.part_id.as_str() == mesh.part_id)
            })
            .cloned()
            .collect();
        ensure!(!available.is_empty(), "The mesh’s Part has no bones");
        let bound = mesh
            .skinning
            .iter()
            .flat_map(|s| s.referenced_bones().into_keys().map(str::to_owned))
            .collect();
        let chosen = mesh
            .parent_id
            .iter()
            .filter(|id| available.contains(id.as_str()))
            .map(|id| id.as_str().to_owned())
            .collect();
        self.binding_bones = Some(BindSelection {
            mesh: mesh.id.clone(),
            available,
            bound,
            chosen,
            version: document.session.version(),
        });
        Ok(())
    }

    pub(crate) fn bone_weight_controls(&self, document: &Document) -> Option<BoneWeightControls> {
        let object = selected_mesh(document)?;
        let model = document.model();
        let mesh = model.mesh(&object.id)?;
        let skin = mesh.skinning.as_ref()?;
        let bound = skin.referenced_bones();
        let pending = self
            .weight_bone
            .as_deref()
            .filter(|_| self.pending_weight_mesh.as_deref() == Some(mesh.id.as_str()));
        let mut bones = Vec::new();
        let mut colors = HashMap::new();
        for (index, record) in model
            .bone_order()
            .iter()
            .filter_map(|id| model.bone_record(id))
            .filter(|record| record.part_id.as_str() == mesh.part_id)
            .enumerate()
        {
            let bone = &record.bone;
            if bound.contains_key(bone.id.as_str()) || pending == Some(bone.id.as_str()) {
                // Use the Part index so a shared bone keeps its color across meshes.
                colors.insert(bone.id.clone(), weight_bone_color(index));
                bones.push((bone.id.clone(), bone.name.clone()));
            }
        }
        let active = self
            .weight_bone
            .as_ref()
            .filter(|id| colors.contains_key(*id))
            .or_else(|| {
                bones
                    .iter()
                    .find(|(id, _)| bound.get(id.as_str()) == Some(&true))
                    .map(|b| &b.0)
            })
            .or_else(|| bones.first().map(|b| &b.0))?
            .clone();
        let ids: HashSet<_> = self
            .components
            .iter()
            .filter(|c| &c.object == object)
            .map(|c| c.id)
            .collect();
        let mut values = skin
            .vertices
            .iter()
            .filter(|v| ids.contains(&v.vertex_id))
            .map(|v| bone_weight(v, &active));
        let uniform = values
            .next()
            .filter(|w| values.all(|v| (v - *w).abs() < 0.00001));
        Some(BoneWeightControls {
            bones,
            colors,
            active,
            mode: self.bone_weight_mode.with_alt(self.alt),
            selected: ids.len(),
            uniform,
        })
    }

    pub(crate) fn pick_weight_bone(
        &mut self,
        document: &Document,
        id: &str,
        allow_unbound: bool,
    ) -> bool {
        let model = document.model();
        let Some(mesh) = selected_mesh(document).and_then(|r| model.mesh(&r.id)) else {
            return false;
        };
        if let Some(pick) = &mut self.binding_bones {
            if pick.available.contains(id) && !pick.bound.contains(id) {
                if let Some(index) = pick.chosen.iter().position(|b| b == id) {
                    pick.chosen.remove(index);
                } else {
                    pick.chosen.push(id.to_owned());
                }
            }
            return true;
        }
        let Some(skin) = &mesh.skinning else {
            return false;
        };
        if !model
            .bone_record(id)
            .is_some_and(|b| b.part_id.as_str() == mesh.part_id)
        {
            return false;
        }
        let bound = skin.references_bone(id);
        if !bound
            && !allow_unbound
            && !(self.weight_bone.as_deref() == Some(id)
                && self.pending_weight_mesh.as_deref() == Some(mesh.id.as_str()))
        {
            return false;
        }
        self.pending_weight_mesh = (!bound).then(|| mesh.id.clone());
        self.weight_bone = Some(id.to_owned());
        true
    }

    pub(super) fn weight_bone_hit(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        controls: &BoneWeightControls,
        point: ViewportPoint,
    ) -> Option<ObjectRef> {
        let visibility = self.deformer_visibility_for(frame);
        frame
            .geometry
            .skeleton
            .hits(
                point,
                frame.transform,
                &document.object_state_index(),
                |bone| {
                    frame.geometry.in_isolation_scope(bone)
                        && controls.colors.contains_key(&bone.id)
                        && (!visibility.hide_unselected_bone_controls || controls.active == bone.id)
                },
                false,
            )
            .next()
            .map(|(bone, ..)| bone.object.clone())
    }

    pub(super) fn begin_weight_gesture(
        &mut self,
        document: &Document,
        frame: &CanvasFrame,
        press: Press,
        primary: bool,
    ) -> Option<Gesture> {
        if document.session.observed_version() != document.session.version() {
            return None;
        }
        let object = selected_mesh(document)?.clone();
        if !frame.geometry.in_isolation_scope(&object)
            || !frame.geometry.mesh_visible(&object.id)
            || document
                .ensure_editable(std::slice::from_ref(&object))
                .is_err()
        {
            return None;
        }
        let controls = self.bone_weight_controls(document)?;
        let model = document.model();
        let skin = model.mesh(&object.id)?.skinning.clone()?;
        let scene_mesh = frame.geometry.mesh(&object.id)?;
        let positions: HashMap<_, _> = scene_mesh
            .vertices
            .iter()
            .map(|&(id, p)| (id, frame.transform.to_viewport(p)))
            .collect();
        let points: Vec<_> = skin
            .vertices
            .iter()
            .map(|v| positions.get(&v.vertex_id).copied())
            .collect::<Option<_>>()?;
        let bone_at_press = (!primary && !press.alt && !press.shift)
            .then(|| self.weight_bone_hit(document, frame, &controls, press.point))
            .flatten()
            .map(|bone| bone.id);
        let mut marquee = primary;
        if controls.mode == BoneWeightMode::Direct && !primary {
            let near = points
                .iter()
                .enumerate()
                .map(|(i, p)| (i, crate::picking::distance2(*p, press.point)))
                .filter(|(_, d)| *d <= 36.)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = near {
                let component = ComponentRef {
                    object: object.clone(),
                    id: skin.vertices[i].vertex_id,
                };
                if !self.components.contains(&component) {
                    self.components = vec![component];
                }
            } else if let Some(bone) = bone_at_press {
                self.pick_weight_bone(document, &bone, false);
                return None;
            } else {
                marquee = true;
            }
        }
        let ids: HashSet<_> = self
            .components
            .iter()
            .filter(|c| c.object == object)
            .map(|c| c.id)
            .collect();
        let eligible = skin
            .vertices
            .iter()
            .map(|v| ids.is_empty() || ids.contains(&v.vertex_id))
            .collect();
        let new_bone_worlds = if !marquee && !skin.references_bone(&controls.active) {
            let rig = model.prepared_rig().ok()??;
            Some(
                model
                    .bone_order()
                    .iter()
                    .cloned()
                    .zip(rig.bind_worlds().iter().copied())
                    .collect(),
            )
        } else {
            None
        };
        Some(Gesture::BoneWeights(WeightGesture {
            mesh: object,
            previous: press.point,
            version: document.session.version(),
            press,
            base_mode: self.bone_weight_mode,
            segment_mode: controls.mode,
            pick_on_click: bone_at_press.filter(|_| controls.mode != BoneWeightMode::Direct),
            active: controls.active,
            settings: self.brushes.bone,
            peak: vec![0.; points.len()],
            points,
            eligible,
            new_bone_worlds,
            candidate: (*skin).clone(),
            baseline: skin,
            marquee,
            append: primary,
        }))
    }
}

pub(super) struct WeightGesture {
    pub press: Press,
    mesh: ObjectRef,
    version: zipzi_sdk::Version,
    base_mode: BoneWeightMode,
    segment_mode: BoneWeightMode,
    active: String,
    pub(super) pick_on_click: Option<String>,
    settings: BrushSelectionSettings,
    points: Vec<ViewportPoint>,
    eligible: Vec<bool>,
    peak: Vec<f32>,
    new_bone_worlds: Option<HashMap<String, BoneWorld>>,
    baseline: Arc<MeshSkinning>,
    candidate: MeshSkinning,
    previous: ViewportPoint,
    marquee: bool,
    append: bool,
}
impl WeightGesture {
    pub fn current(&self, d: &Document) -> bool {
        d.session.version() == self.version
    }
    pub fn accepts_frame(&self, v: FrameVersion) -> bool {
        v.binding == self.press.version.binding
            && v.viewport == self.press.version.viewport
            && v.scene >= self.press.version.scene
    }
    pub fn selection_operation(&self) -> Option<CanvasSelectionOperation> {
        self.marquee.then_some(if self.append {
            CanvasSelectionOperation::Add
        } else {
            CanvasSelectionOperation::Replace
        })
    }
    pub fn kind(&self) -> CanvasGestureKind {
        if self.marquee {
            CanvasGestureKind::BoxSelect
        } else if self.base_mode == BoneWeightMode::Direct {
            CanvasGestureKind::Move
        } else {
            CanvasGestureKind::BrushWeights
        }
    }
    pub fn overlay(&self, out: &mut OverlaySnapshot) {
        if self.marquee && self.press.dragged {
            out.marquee = Some((self.press.point, self.press.current));
        }
    }
    pub fn update(&mut self, d: &mut Document) -> Result<bool> {
        ensure!(self.current(d), "Mesh changed during the weight edit");
        if self.marquee {
            return Ok(false);
        }
        if self.pick_on_click.is_some() {
            if !self.press.dragged {
                return Ok(false);
            }
            self.pick_on_click = None;
        }
        let current = self.press.current;
        let mode = self.base_mode.with_alt(self.press.alt);
        if mode != self.segment_mode {
            // A modifier changes the cursor immediately. Only paint when the pointer moves.
            if current == self.previous {
                return Ok(false);
            }
            self.segment_mode = mode;
            self.baseline = Arc::new(self.candidate.clone());
            self.peak.fill(0.);
        }
        if mode == BoneWeightMode::Direct && !self.press.dragged {
            return Ok(false);
        }
        if let Some(worlds) = self.new_bone_worlds.take() {
            bind_unbound_bone(&mut self.candidate, &self.active, &worlds)?;
            self.baseline = Arc::new(self.candidate.clone());
        }
        let mut changed = false;
        for (i, &p) in self.points.iter().enumerate() {
            if !self.eligible[i] {
                continue;
            }
            let source = &self.baseline.vertices[i];
            let old = bone_weight(source, &self.active);
            let target = if mode == BoneWeightMode::Direct {
                old + (self.press.point.y - current.y) / 100.
            } else {
                let mut brush = self.settings;
                brush.weight = 1.;
                let coverage = brush.influence(p, self.previous, current);
                if coverage <= self.peak[i] {
                    continue;
                }
                self.peak[i] = coverage;
                match mode {
                    BoneWeightMode::Add => old + coverage * self.settings.weight,
                    BoneWeightMode::Remove => old - coverage * self.settings.weight,
                    BoneWeightMode::Replace => old + (self.settings.weight - old) * coverage,
                    BoneWeightMode::Direct => unreachable!(),
                }
            };
            let mut next = source.clone();
            assign_weight(&mut next, &self.active, target)?;
            if self.candidate.vertices[i] != next {
                self.candidate.vertices[i] = next;
                changed = true;
            }
        }
        self.previous = current;
        if changed {
            d.preview_bone_weights(&self.mesh.id, self.candidate.clone())?;
        }
        Ok(changed)
    }
    pub fn finish(&self, d: &mut Document, components: &mut Vec<ComponentRef>) -> Result<()> {
        if self.marquee {
            if !self.append {
                components.clear();
            }
            let area = SelectionRegion::rectangle(self.press.point, self.press.current);
            for (i, &p) in self.points.iter().enumerate() {
                let hit = if self.press.dragged {
                    area.contains(p)
                } else {
                    crate::picking::distance2(p, self.press.point) <= 36.
                };
                if hit {
                    let c = ComponentRef {
                        object: self.mesh.clone(),
                        id: self.baseline.vertices[i].vertex_id,
                    };
                    if !components.contains(&c) {
                        components.push(c);
                    }
                }
            }
        } else if d.has_bone_weight_edit() {
            d.finish_edit()?;
        }
        Ok(())
    }
    pub fn cancel(&self, d: &mut Document, c: &mut Vec<ComponentRef>) -> bool {
        c.clone_from(&self.press.components);
        if d.has_bone_weight_edit() {
            d.cancel_edit();
            true
        } else {
            false
        }
    }
}

fn weight_bone_color(index: usize) -> u32 {
    const COLORS: [u32; 9] = [
        0x00d4ab, 0xff8324, 0x536bff, 0xff3490, 0xb7ed18, 0xb44bff, 0x05bfff, 0xffce16, 0xfd4942,
    ];
    if let Some(&color) = COLORS.get(index) {
        return color;
    }
    // Step through hues by the golden angle instead of repeating the first nine bones.
    let hue = ((index - COLORS.len()) as f64 * 0.38196601125 + 0.32).fract() * 6.;
    let x = (237. * (1. - (hue % 2. - 1.).abs())).round() as u8 + 14;
    let rgb = match hue as u8 {
        0 => [251, x, 14],
        1 => [x, 251, 14],
        2 => [14, 251, x],
        3 => [14, x, 251],
        4 => [x, 14, 251],
        _ => [251, 14, x],
    };
    u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]])
}

fn mixed_weight_rgba(slices: &[(u32, f32)]) -> u32 {
    let mut channels = [0.; 3];
    let mut total = 0.;
    for &(rgb, weight) in slices {
        let [_, r, g, b] = rgb.to_be_bytes();
        for (sum, channel) in channels.iter_mut().zip([r, g, b]) {
            *sum += f32::from(channel) * weight;
        }
        total += weight;
    }
    if total == 0. {
        return 0;
    }
    let [r, g, b] = channels.map(|sum| (sum / total).round() as u8);
    u32::from_be_bytes([r, g, b, 224])
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeightPie {
    pub position: ViewportPoint,
    pub selected: bool,
    pub slices: Vec<(u32, f32)>,
}

impl ToolController {
    pub(super) fn weight_overlay(
        &self,
        d: &Document,
        f: &CanvasFrame,
        controls: &BoneWeightControls,
        out: &mut OverlaySnapshot,
    ) {
        out.handles.clear();
        out.glue_labels.clear();
        let Some(object) = selected_mesh(d) else {
            return;
        };
        if !f.geometry.in_isolation_scope(object) || !f.geometry.mesh_visible(&object.id) {
            return;
        }
        out.point_unavailable = d
            .ensure_editable(std::slice::from_ref(object))
            .err()
            .map(|e| e.to_string());
        let model = d.model();
        let Some(skin) = model.mesh(&object.id).and_then(|m| m.skinning.as_deref()) else {
            return;
        };
        let Some(mesh) = f.geometry.mesh(&object.id) else {
            return;
        };
        let selected: HashSet<_> = self
            .components
            .iter()
            .filter(|c| &c.object == object)
            .map(|c| c.id)
            .collect();
        let vertices: HashMap<_, _> = mesh
            .vertices
            .iter()
            .map(|&(id, p)| (id, f.transform.to_viewport(p)))
            .collect();
        let bone_slots: HashMap<_, _> = controls
            .bones
            .iter()
            .enumerate()
            .map(|(slot, (id, _))| (id.as_str(), slot))
            .collect();
        let mut influences = Vec::new();
        let mut values = HashMap::with_capacity(vertices.len());
        for v in &skin.vertices {
            let Some(&p) = vertices.get(&v.vertex_id) else {
                continue;
            };
            influences.clear();
            influences.extend(
                v.influences
                    .iter()
                    .filter(|i| i.bind.weight > 0.)
                    .map(|i| (bone_slots[i.bind.bone_id.as_str()], i.bind.weight)),
            );
            influences.sort_unstable_by_key(|&(slot, _)| slot);
            let slices: Vec<_> = influences
                .chunk_by(|a, b| a.0 == b.0)
                .map(|group| {
                    let id = &controls.bones[group[0].0].0;
                    (controls.colors[id], group.iter().map(|&(_, w)| w).sum())
                })
                .collect();
            values.insert(v.vertex_id, (p, mixed_weight_rgba(&slices)));
            out.weight_pies.push(WeightPie {
                position: p,
                selected: selected.contains(&v.vertex_id),
                slices,
            });
        }
        out.weight_triangles = mesh
            .triangles
            .iter()
            .filter_map(|ids| {
                let [Some(a), Some(b), Some(c)] = ids.map(|i| values.get(&i)) else {
                    return None;
                };
                Some([*a, *b, *c])
            })
            .collect();
        if out.active_gesture != Some(CanvasGestureKind::BoxSelect)
            && out.point_unavailable.is_none()
        {
            let operation = match controls.mode {
                BoneWeightMode::Direct => return,
                BoneWeightMode::Add => CanvasSelectionOperation::Add,
                BoneWeightMode::Remove => CanvasSelectionOperation::Remove,
                BoneWeightMode::Replace => CanvasSelectionOperation::Replace,
            };
            out.selection_brush = self.brush_footprint(f, self.brushes.bone, operation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_core::Vec2;

    fn influence(id: u32, bone: &str, x: f32, weight: f32) -> MeshSkinInfluence {
        MeshSkinInfluence {
            id,
            bind: BoneInfluence {
                bone_id: bone.into(),
                local: Vec2::new(x, 2.),
                weight,
            },
        }
    }

    #[test]
    fn duplicates_keep_bind_points_and_proportions_in_an_unlimited_influence_list() {
        let mut vertex = MeshSkinVertex {
            vertex_id: 32,
            influences: vec![
                influence(7, "a", 1., 0.125),
                influence(2, "b", 2., 0.125),
                influence(9, "a", 3., 0.375),
                influence(6, "c", 4., 0.125),
                influence(3, "d", 5., 0.25),
            ],
        };
        let mut expected = vertex.clone();
        for (i, weight) in expected
            .influences
            .iter_mut()
            .zip([0.0625, 0.1875, 0.1875, 0.1875, 0.375])
        {
            i.bind.weight = weight;
        }
        assign_weight(&mut vertex, "a", 0.25).unwrap();
        assert_eq!(vertex, expected);
        assign_weight(&mut vertex, "a", 1.).unwrap();
        assert_eq!(vertex.influences.len(), 5);
        assert_eq!(bone_weight(&vertex, "a"), 1.);
        assert_eq!(bone_weight(&vertex, "d"), 0.);
        let sole = vertex.clone();
        assign_weight(&mut vertex, "a", 0.).unwrap();
        assert_eq!(vertex, sole);
    }

    #[test]
    fn absent_bind_point_and_explicit_zero_weight_bind_point_are_distinct() {
        let mut sparse = MeshSkinVertex {
            vertex_id: 37,
            influences: vec![influence(4, "sleeve", 80., 1.)],
        };
        let mut bound = sparse.clone();
        bound.influences.push(influence(9, "shoulder", 42., 0.));
        assign_weight(&mut sparse, "shoulder", 0.25).unwrap();
        assign_weight(&mut bound, "shoulder", 0.25).unwrap();
        assert_eq!(sparse.influences[1].bind.local, Vec2::default());
        assert_eq!(bound.influences[1], influence(9, "shoulder", 42., 0.25));
        for v in [sparse, bound] {
            assert_eq!(bone_weight(&v, "sleeve"), 0.75);
            assert_eq!(bone_weight(&v, "shoulder"), 0.25);
        }
    }

    #[test]
    fn new_influence_uses_setup_position_and_a_free_local_id() {
        let source = BoneWorld {
            origin: [10., 2.],
            x_axis: [1., 0.],
            y_axis: [0., 1.],
        };
        let target = BoneWorld {
            origin: [15., 0.],
            x_axis: [0., 2.],
            y_axis: [-1., 0.],
        };
        let mut worlds = HashMap::from([("a".into(), source), ("b".into(), target)]);
        let original = MeshSkinVertex {
            vertex_id: 3,
            influences: vec![influence(u32::MAX, "a", 3., 1.)],
        };
        let mut skin = MeshSkinning {
            vertices: vec![original.clone()].into(),
        };
        bind_unbound_bone(&mut skin, "b", &worlds).unwrap();
        let vertex = &mut skin.vertices[0];
        assign_weight(vertex, "b", 0.25).unwrap();
        assert_eq!(vertex.influences[0].id, u32::MAX);
        assert_eq!(vertex.influences[0].bind.weight, 0.75);
        assert_eq!(vertex.influences[1], influence(0, "b", 2., 0.25));
        assign_weight(vertex, "b", 0.).unwrap();
        assert_eq!(vertex.influences[1].id, 0);
        worlds.get_mut("b").unwrap().x_axis = [0., 0.];
        let mut unchanged = MeshSkinning {
            vertices: vec![original.clone()].into(),
        };
        assert!(bind_unbound_bone(&mut unchanged, "b", &worlds).is_err());
        assert_eq!(unchanged.vertices[0], original);
    }
}
