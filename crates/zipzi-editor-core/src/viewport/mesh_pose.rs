//! Mesh deform authoring against one presented animation frame.
use super::warp_inverse::WarpInverse;
use crate::control_edit::ControlSpace;
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{Vec2, VertexId};

pub(super) struct MeshPoseDrag {
    vertex: VertexId,
    slot: usize,
    baseline: Vec2,
    center: ModelPoint,
    press: ViewportPoint,
    transform: ViewportTransform,
    space: ControlSpace,
    warp: Option<WarpInverse>,
    moved: bool,
}

impl MeshPoseDrag {
    pub(super) fn new(
        editor: &Editor,
        scene: &CanvasScene,
        transform: ViewportTransform,
        press: ViewportPoint,
        mesh: &ObjectRef,
        vertex: VertexId,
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
            !scene.glue_moves_vertex(&mesh.id, vertex),
            "{name}: Glue drives this vertex. Edit its local value in Timeline"
        );
        let model = document.model();
        let native = model
            .mesh(&mesh.id)
            .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
        ensure!(
            native.skinning.is_none(),
            "{name}: choose a bone influence for this skinned vertex"
        );
        let baseline = editor.mesh_deform_position(&mesh.id, vertex, None, time)?;
        let space = ControlSpace::new(document, scene, native.parent())?;
        let warp = space
            .warp_lattice()
            .map(|((rows, columns, quad), points)| WarpInverse::new(rows, columns, quad, points))
            .transpose()?;
        let drag = Self {
            vertex,
            slot,
            baseline,
            center,
            press,
            transform,
            space,
            warp,
            moved: false,
        };
        drag.verify_point(drag.space.to_model(baseline), center)
            .map_err(|error| anyhow!("{name}: {error}. Edit its local value in Timeline"))?;
        Ok(drag)
    }

    pub(super) fn target(&mut self, point: ViewportPoint) -> Result<Option<(Vec2, ModelPoint)>> {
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
            x: self.center.x + dx / self.transform.scale,
            y: self.center.y - dy / self.transform.scale,
        };
        let local = match &self.warp {
            Some(warp) => warp.invert(desired.x, desired.y)?,
            None => self.space.from_model(desired, self.baseline)?,
        };
        self.verify_point(self.space.to_model(local), desired)?;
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
    pub(super) fn verify_candidate(
        &self,
        editor: &Editor,
        mesh: &str,
        desired: ModelPoint,
    ) -> Result<()> {
        let edit = editor
            .timeline_edit()
            .ok_or_else(|| anyhow!("The deform draft ended"))?;
        let model = editor.document().unwrap().skeletal_document();
        let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
        preview.sample_clip(Some(&edit.candidate), edit.local_time as f32)?;
        let frame = preview.evaluate_drawables()?;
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
