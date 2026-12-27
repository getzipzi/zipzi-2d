use crate::{CanvasScene, ControlGeometry, Document, ModelPoint};
use anyhow::{Result, ensure};
use zipzi_core::Vec2;

#[derive(Clone, Debug)]
pub(crate) struct ControlSpace {
    pub parent: Option<ControlGeometry>,
    pub parent_shape: Option<(usize, usize, bool)>,
    parent_points: Vec<f32>,
    bone_world: Option<zipzi_core::skeleton::BoneWorld>,
}

impl ControlSpace {
    pub fn new(document: &Document, scene: &CanvasScene, parent_id: &str) -> Result<Self> {
        Self::for_model(&document.model(), scene, parent_id)
    }
    pub(crate) fn for_model(
        model: &zipzi_core::state::DocumentState,
        scene: &CanvasScene,
        parent_id: &str,
    ) -> Result<Self> {
        let parent_shape = model
            .transform(parent_id)
            .map(|t| &t.warp)
            .map(|w| (w.rows as usize, w.columns as usize, w.quad));
        Self::from_scene(scene, parent_id, parent_shape)
    }
    pub(crate) fn from_scene(
        scene: &CanvasScene,
        parent_id: &str,
        parent_shape: Option<(usize, usize, bool)>,
    ) -> Result<Self> {
        let bone_world = scene.skeleton.worlds.get(parent_id).copied();
        let parent = if parent_id.is_empty() || bone_world.is_some() {
            None
        } else {
            Some(
                scene
                    .control(parent_id)
                    .filter(|c| c.enabled)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Parent deformer is unavailable"))?,
            )
        };
        let parent_points = parent.as_ref().map_or_else(Vec::new, |p| {
            p.points.iter().flat_map(|p| [p.x, p.y]).collect()
        });
        Ok(Self {
            parent,
            parent_shape,
            parent_points,
            bone_world,
        })
    }
    pub fn to_model(&self, p: Vec2) -> ModelPoint {
        if let Some(world) = self.bone_world {
            let p = world.geometry_point(p);
            return ModelPoint { x: p.x, y: p.y };
        }
        let Some(_) = &self.parent else {
            return ModelPoint { x: p.x, y: p.y };
        };
        let (rows, columns, quad) = self.parent_shape.unwrap();
        let input = [p.x, p.y];
        let mut output = [0., 0.];
        zipzi_core::deformers::warp_points(
            rows as i32,
            columns as i32,
            quad,
            &self.parent_points,
            &input,
            &mut output,
            1,
        );
        ModelPoint {
            x: output[0],
            y: output[1],
        }
    }
    pub fn from_model(&self, desired: ModelPoint, initial: Vec2) -> Result<Vec2> {
        self.from_model_with_tolerance(desired, initial, 0.001)
    }
    pub(crate) fn from_model_with_tolerance(
        &self,
        desired: ModelPoint,
        initial: Vec2,
        tolerance: f32,
    ) -> Result<Vec2> {
        if let Some(world) = self.bone_world {
            let before = self.to_model(initial);
            if (desired.x - before.x).hypot(desired.y - before.y) < tolerance {
                return Ok(initial);
            }
            let [x, y] = world
                .inverse_point([desired.x.into(), desired.y.into()])
                .ok_or_else(|| anyhow::anyhow!("The parent bone transform is singular"))?;
            let local = Vec2::new(x as f32, y as f32);
            ensure!(
                local.x.is_finite() && local.y.is_finite(),
                "Invalid bone-local position"
            );
            return Ok(local);
        }
        if self.parent.is_none() {
            return Ok(Vec2::new(desired.x, desired.y));
        }
        Ok(zipzi_core::evaluation::pose_edit::invert_warp_point(
            Vec2::new(desired.x, desired.y),
            initial,
            tolerance,
            |p| {
                let mapped = self.to_model(p);
                Vec2::new(mapped.x, mapped.y)
            },
        )?)
    }
}
