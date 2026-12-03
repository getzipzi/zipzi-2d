//! Mesh deform authoring against one presented animation frame.
use super::warp_inverse::WarpInverse;
use crate::control_edit::ControlSpace;
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::BoneWorld;
use zipzi_core::{Vec2, VertexId};

pub(super) struct MeshPoseDrag {
    vertex: VertexId,
    slot: usize,
    baseline: Vec2,
    center: ModelPoint,
    press: ViewportPoint,
    transform: ViewportTransform,
    mapping: MeshMapping,
    moved: bool,
}

enum MeshMapping {
    Ordinary {
        space: ControlSpace,
        warp: Option<WarpInverse>,
    },
    Influence {
        basis: BoneWorld,
    },
}

impl MeshPoseDrag {
    pub(super) fn new(
        editor: &Editor,
        scene: &CanvasScene,
        transform: ViewportTransform,
        press: ViewportPoint,
        mesh: &ObjectRef,
        vertex: VertexId,
        influence: Option<u32>,
        time: f32,
    ) -> Result<Self> {
        let document = editor
            .document()
            .ok_or_else(|| anyhow!("Document closed"))?;
        let name = document.object_index().name(mesh).to_owned();
        let drawable = scene
            .mesh(&mesh.id)
            .filter(|_| scene.mesh_visible(&mesh.id))
            .ok_or_else(|| anyhow!("{name} is hidden at the write frame"))?;
        let (slot, &(_, center)) = drawable
            .vertices
            .iter()
            .enumerate()
            .find(|(_, (id, _))| *id == vertex)
            .ok_or_else(|| anyhow!("Vertex no longer exists"))?;
        ensure!(
            !scene.glue_driven_vertices(&mesh.id).any(|id| id == vertex),
            "{name}: Glue drives this vertex. Edit its local value in Timeline"
        );
        let model = document.model();
        let native = model
            .mesh(&mesh.id)
            .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
        let baseline = editor.mesh_deform_position(&mesh.id, vertex, influence, time)?;
        let mapping = if let Some(skinning) = &native.skinning {
            let input = skinning
                .vertex(vertex)
                .and_then(|vertex| vertex.influences.iter().find(|i| Some(i.id) == influence))
                .ok_or_else(|| anyhow!("{name}: select a bone influence"))?;
            let bone = &input.bind.bone_id;
            let bone_name = document
                .object_index()
                .name(&ObjectRef::new(ObjectKind::Bone, bone))
                .to_owned();
            let world = scene
                .skeleton
                .worlds
                .get(bone)
                .ok_or_else(|| anyhow!("{bone_name}: bone pose is unavailable"))?;
            let weight = f64::from(input.bind.weight);
            ensure!(
                weight > 0.,
                "{bone_name}: the selected influence has zero weight"
            );
            let basis = BoneWorld {
                origin: [0., 0.],
                x_axis: world.x_axis.map(|x| x * weight),
                y_axis: world.y_axis.map(|y| y * weight),
            };
            ensure!(
                basis.authoring_point([0., 0.]).is_some(),
                "{bone_name}: the selected influence has a singular basis"
            );
            MeshMapping::Influence { basis }
        } else {
            let space = ControlSpace::new(document, scene, native.parent())?;
            let warp = space
                .warp_lattice()
                .map(|((rows, columns, quad), points)| {
                    WarpInverse::new(rows, columns, quad, points)
                })
                .transpose()?;
            MeshMapping::Ordinary { space, warp }
        };
        let drag = Self {
            vertex,
            slot,
            baseline,
            center,
            press,
            transform,
            mapping,
            moved: false,
        };
        if let MeshMapping::Ordinary { space, .. } = &drag.mapping {
            drag.verify_point(space.to_model(baseline), center)
                .map_err(|error| anyhow!("{name}: {error}. Edit its local value in Timeline"))?;
        }
        Ok(drag)
    }

    pub(super) fn target(
        &mut self,
        point: ViewportPoint,
        weight: f32,
    ) -> Result<Option<(Vec2, ModelPoint)>> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        let dx = point.x - self.press.x;
        let dy = point.y - self.press.y;
        self.moved |= dx.hypot(dy) >= 2.;
        if !self.moved || (dx == 0. && dy == 0.) {
            return Ok(None);
        }
        let desired = ModelPoint {
            x: self.center.x + dx * weight / self.transform.scale,
            y: self.center.y - dy * weight / self.transform.scale,
        };
        let (local, reproduced) = match &self.mapping {
            MeshMapping::Ordinary { space, warp } => {
                let local = match warp {
                    Some(warp) => warp.invert(desired.x, desired.y)?,
                    None => space.from_model(desired, self.baseline)?,
                };
                (local, space.to_model(local))
            }
            MeshMapping::Influence { basis } => {
                // The complete displayed point already contains contributions
                // from every other influence, the binding and imported deform.
                let delta = [
                    f64::from(desired.x) - f64::from(self.center.x),
                    f64::from(desired.y) - f64::from(self.center.y),
                ];
                let [x, y] = basis.authoring_point(delta).ok_or_else(|| {
                    anyhow!("Cannot invert displacement for the selected influence")
                })?;
                let local = Vec2::new(
                    (f64::from(self.baseline.x) + x) as f32,
                    (f64::from(self.baseline.y) + y) as f32,
                );
                let [x, y] = basis.point([
                    f64::from(local.x) - f64::from(self.baseline.x),
                    f64::from(local.y) - f64::from(self.baseline.y),
                ]);
                let reproduced = ModelPoint {
                    x: (f64::from(self.center.x) + x) as f32,
                    y: (f64::from(self.center.y) + y) as f32,
                };
                (local, reproduced)
            }
        };
        self.verify_point(reproduced, desired)?;
        Ok((local != self.baseline).then_some((local, desired)))
    }

    fn verify_point(&self, actual: ModelPoint, desired: ModelPoint) -> Result<()> {
        let error = (actual.x - desired.x).hypot(actual.y - desired.y) * self.transform.scale;
        ensure!(
            error <= 0.1,
            "The displayed deformation does not reproduce this vertex position"
        );
        Ok(())
    }

    /// Settle release through the ordinary animation evaluator. This also
    /// catches downstream or imported contributions the local inverse did not model.
    pub(super) fn candidate_frame(editor: &Editor) -> Result<zipzi_core::DrawableFrame> {
        let edit = editor
            .timeline_edit()
            .ok_or_else(|| anyhow!("The deform draft ended"))?;
        let model = editor.document().unwrap().skeletal_document();
        let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
        preview.sample_clip(Some(&edit.candidate), edit.local_time as f32)?;
        Ok(preview.evaluate_drawables()?)
    }
    pub(super) fn verify_candidate(
        &self,
        frame: &zipzi_core::DrawableFrame,
        mesh: &str,
        desired: ModelPoint,
    ) -> Result<()> {
        let vertex = frame
            .drawables
            .iter()
            .find(|d| d.id == mesh && d.enabled && d.visible)
            .and_then(|d| d.positions.get(self.slot))
            .ok_or_else(|| anyhow!("Vertex {} is unavailable in the candidate", self.vertex))?;
        self.verify_point(
            ModelPoint {
                x: vertex.x,
                y: vertex.y,
            },
            desired,
        )
    }
}
