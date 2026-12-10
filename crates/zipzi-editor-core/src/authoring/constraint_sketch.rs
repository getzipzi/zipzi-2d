//! Owned path sketch candidate shared by the viewport and constraint authoring.
use super::{Document, SkeletalConstraintPlan};
use crate::{CanvasFrame, CanvasInput, OverlaySnapshot, OverlayVertex, constraint_paths::viewport};
use zipzi_core::{
    Vec2,
    skeleton::{BoneWorld, ControlKind, ControlShape},
};
use zipzi_sdk::RigEdit;

#[derive(Debug, thiserror::Error)]
pub enum PathSketchError {
    #[error("The selected bone transform is singular")]
    Singular,
    #[error("Draw at least two path points")]
    NeedsPoints,
    #[error("Select a slot")]
    MissingSlot,
    #[error("The slot has no active path")]
    MissingPath,
}

struct NewPath {
    placeholder: String,
    skin: String,
    new_skin: bool,
    name: String,
}
pub struct PathSketch {
    slot: String,
    member: String,
    setup: Option<ControlShape>,
    new: Option<NewPath>,
    points: Vec<[f64; 2]>,
    original: Vec<[f64; 2]>,
    dragging: Option<usize>,
    grab: ([f64; 2], [f64; 2]),
    viewport: Option<crate::ViewportBinding>,
    worlds: std::collections::HashMap<String, BoneWorld>,
    slot_world: BoneWorld,
    evaluator: zipzi_core::evaluation::FrameEvaluator,
    dirty: bool,
    installed: bool,
}
fn vec2(p: [f64; 2]) -> Vec2 {
    Vec2 {
        x: p[0] as f32,
        y: p[1] as f32,
    }
}
fn local(world: BoneWorld, p: [f64; 2]) -> anyhow::Result<Vec2> {
    world
        .authoring_point(p)
        .map(vec2)
        .ok_or_else(|| PathSketchError::Singular.into())
}
impl PathSketch {
    pub fn new(
        doc: &Document,
        pose: &SkeletalConstraintPlan,
        slot: &str,
        provisional_bone: Option<&str>,
        constraint_name: &str,
        draw: bool,
    ) -> anyhow::Result<Self> {
        let model = doc.skeletal_document();
        let bone = model
            .slot(slot)
            .map(|s| s.bone_id.as_str())
            .or_else(|| provisional_bone)
            .ok_or_else(|| PathSketchError::MissingSlot)?;
        let slot_world = pose
            .path_bone_world(bone)
            .ok_or_else(|| PathSketchError::Singular)?;
        let uid = || uuid::Uuid::new_v4().to_string();
        let mut sketch = Self {
            slot: slot.into(),
            member: uid(),
            setup: None,
            new: None,
            points: vec![],
            original: vec![],
            dragging: None,
            grab: Default::default(),
            viewport: None,
            worlds: Default::default(),
            slot_world,
            dirty: false,
            installed: false,
            evaluator: Default::default(),
        };
        if draw {
            let skin = model
                .skin_settings()
                .setup_skins
                .last()
                .or(model.skin_settings().default_skin_id.as_ref());
            sketch.new = Some(NewPath {
                placeholder: uid(),
                skin: skin.cloned().unwrap_or_else(uid),
                new_skin: skin.is_none(),
                name: format!("{constraint_name} path"),
            });
        } else {
            let path = pose.path().ok_or_else(|| PathSketchError::MissingPath)?;
            let shape = model.control_shape(&path.member).unwrap().clone();
            if let Some(skinning) = &shape.skinning {
                for w in skinning.vertices.iter().flat_map(|v| &v.influences) {
                    let id = &w.bind.bone_id;
                    if let Some(world) = pose.path_bone_world(id) {
                        sketch.worlds.insert(id.clone(), world);
                    }
                }
            }
            sketch.member = path.member.clone();
            sketch.points = path.points.clone();
            sketch.original = path.points.clone();
            sketch.setup = Some(shape);
        }
        Ok(sketch)
    }

    pub fn can_preview(&self) -> bool {
        !self.drawing() || self.points.len() >= 2
    }

    pub fn drawing(&self) -> bool {
        self.new.is_some()
    }
    fn edits(&self) -> anyhow::Result<Vec<RigEdit>> {
        if let Some(new) = &self.new {
            let pts = self
                .points
                .iter()
                .map(|p| local(self.slot_world, *p))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let mut vertices = vec![pts[0], pts[0]];
            for (i, ab) in pts.windows(2).enumerate() {
                let (a, b) = (ab[0], ab[1]);
                let last = pts[i.saturating_sub(1)];
                let next = pts[(i + 2).min(pts.len() - 1)];
                vertices.extend([
                    Vec2 {
                        x: a.x + (b.x - last.x) / 6.,
                        y: a.y + (b.y - last.y) / 6.,
                    },
                    Vec2 {
                        x: b.x - (next.x - a.x) / 6.,
                        y: b.y - (next.y - a.y) / 6.,
                    },
                    b,
                ]);
            }
            vertices.push(*pts.last().unwrap());
            let shape = ControlShape {
                vertices,
                kind: ControlKind::Path {
                    closed: false,
                    constant_speed: true,
                    lengths: vec![],
                },
                skinning: None,
                vertex_ids: vec![],
            };
            if self.installed {
                return Ok(vec![RigEdit::PutControlShape {
                    control: self.member.clone(),
                    shape,
                    weights: None,
                }]);
            }
            let mut edits = Vec::new();
            if new.new_skin {
                edits.extend([
                    RigEdit::CreateSkin {
                        id: new.skin.clone(),
                        name: "Default".into(),
                    },
                    RigEdit::SetDefaultSkin {
                        skin: Some(new.skin.clone()),
                    },
                ]);
            }
            edits.extend([
                RigEdit::CreatePlaceholder {
                    id: new.placeholder.clone(),
                    slot: self.slot.clone(),
                    name: new.name.clone(),
                },
                RigEdit::CreateControlShape {
                    id: self.member.clone(),
                    slot: self.slot.clone(),
                    name: new.name.clone(),
                    shape,
                    weights: None,
                },
                RigEdit::SetSkinMapping {
                    skin: new.skin.clone(),
                    slot: self.slot.clone(),
                    placeholder: new.placeholder.clone(),
                    target: Some(zipzi_contract::authoring::SkinMappingTarget::Control(
                        self.member.clone(),
                    )),
                    enable_mesh: false,
                },
                RigEdit::SetSlotPlaceholder {
                    slot: self.slot.clone(),
                    placeholder: Some(new.placeholder.clone()),
                },
            ]);
            return Ok(edits);
        }
        let mut shape = self.setup.clone().unwrap();
        for (i, (p, old)) in self
            .points
            .iter()
            .zip(&self.original)
            .enumerate()
            .filter(|(_, (p, o))| p != o)
        {
            let delta = [p[0] - old[0], p[1] - old[1]];
            if let Some(skinning) = &mut shape.skinning {
                let vertex = skinning
                    .vertices
                    .iter_mut()
                    .find(|v| v.vertex_id == shape.vertex_ids[i])
                    .ok_or_else(|| anyhow::anyhow!("Missing path vertex"))?;
                let sum: f64 = vertex
                    .influences
                    .iter()
                    .map(|w| f64::from(w.bind.weight))
                    .sum();
                anyhow::ensure!(sum > 0., PathSketchError::Singular);
                for w in vertex.influences.iter_mut().filter(|w| w.bind.weight != 0.) {
                    let world = self
                        .worlds
                        .get(&w.bind.bone_id)
                        .ok_or(PathSketchError::Singular)?;
                    let offset = world
                        .inverse_vector(delta.map(|x| x / sum))
                        .ok_or(PathSketchError::Singular)?;
                    w.bind.local.x += offset[0] as f32;
                    w.bind.local.y += offset[1] as f32;
                }
            } else {
                shape.vertices[i] = local(self.slot_world, *p)?;
            }
        }
        Ok(vec![RigEdit::PutControlShape {
            control: self.member.clone(),
            shape,
            weights: None,
        }])
    }
    pub fn update_preview(
        &mut self,
        plan: &mut SkeletalConstraintPlan,
        doc: &Document,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.new.is_none() || self.points.len() >= 2,
            PathSketchError::NeedsPoints
        );
        if self.dirty {
            plan.revise_path(doc, self.edits()?, &mut self.evaluator)?;
            self.installed = true;
            self.dirty = false;
        }
        Ok(())
    }
    fn visible_point(&self, i: usize) -> bool {
        !matches!(
            self.setup.as_ref().map(|s| &s.kind),
            Some(ControlKind::Path { closed: false, .. })
        ) || (i > 0 && i + 1 < self.points.len())
    }
    pub fn overlay(&self, frame: &CanvasFrame, o: &mut OverlaySnapshot) {
        let t = frame.transform;
        o.feedback.constraint_captured =
            self.dragging.is_some() && self.viewport == Some(frame.version.binding);
        for (i, &p) in self
            .points
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible_point(*i))
        {
            o.vertices.push(OverlayVertex {
                id: i as u32,
                position: viewport(t, p),
                selected: true,
                hovered: self.dragging == Some(i),
                kind: Default::default(),
                editable: true,
            });
        }
        o.reference_lines.extend(
            self.points
                .windows(2)
                .map(|p| (viewport(t, p[0]), viewport(t, p[1]))),
        );
    }
    /// Apply a pointer sample. The result indicates whether editing an existing path should publish.
    pub fn input(&mut self, input: CanvasInput, frame: &CanvasFrame) -> Option<bool> {
        if matches!(
            input,
            CanvasInput::Move {
                left_down: false,
                ..
            }
        ) {
            return None;
        }
        let point = match input {
            CanvasInput::Down { point, .. }
            | CanvasInput::Move { point, .. }
            | CanvasInput::Up { point, .. } => point,
            _ => return None,
        };
        let p = frame.transform.to_model(point);
        let at = [f64::from(p.x), f64::from(p.y)];
        match input {
            CanvasInput::Down { .. } => {
                self.viewport = Some(frame.version.binding);
                self.dragging = self
                    .points
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.visible_point(*i))
                    .map(|(i, p)| {
                        let v = viewport(frame.transform, *p);
                        (i, (v.x - point.x).hypot(v.y - point.y))
                    })
                    .filter(|(_, d)| *d <= 8.)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|p| p.0);
                if self.new.is_some() && self.dragging.is_none() {
                    self.points.push(at);
                    self.dirty = true;
                    self.dragging = Some(self.points.len() - 1);
                }
                if let Some(i) = self.dragging {
                    self.grab = (at, self.points[i]);
                }
            }
            _ => {
                if self.viewport != Some(frame.version.binding) {
                    return None;
                }
                let i = self.dragging?;
                let (press, original) = self.grab;
                let next = std::array::from_fn(|axis| original[axis] + (at[axis] - press[axis]));
                self.dirty |= self.points[i] != next;
                self.points[i] = next;
                if matches!(input, CanvasInput::Up { .. }) {
                    self.dragging = None;
                }
            }
        }
        Some(
            !self.drawing()
                && matches!(input, CanvasInput::Up { .. })
                && self.original != self.points,
        )
    }
}
