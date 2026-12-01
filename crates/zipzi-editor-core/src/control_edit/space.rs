use crate::{CanvasScene, ControlGeometry, ControlKind, Document, ModelPoint};
use anyhow::{Result, bail, ensure};
use zipzi_core::Vec2;

#[derive(Clone, Debug)]
pub(crate) struct ControlSpace {
    pub parent: Option<ControlGeometry>,
    pub parent_shape: Option<(usize, usize, bool)>,
    parent_points: Vec<f32>,
    bone_world: Option<zipzi_core::skeleton::BoneWorld>,
    rotation_basis: Option<[Vec2; 2]>,
}

impl ControlSpace {
    pub(crate) fn warp_lattice(&self) -> Option<((usize, usize, bool), &[f32])> {
        Some((self.parent_shape?, &self.parent_points))
    }

    pub fn new(document: &Document, scene: &CanvasScene, parent_id: &str) -> Result<Self> {
        let parent_shape = document
            .model()
            .transform(parent_id)
            .and_then(|t| t.warp())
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
        let rotation_basis = parent
            .as_ref()
            .filter(|p| p.kind == ControlKind::Rotation)
            .map(|p| {
                scene
                    .source
                    .viewport_frame
                    .deformers
                    .iter()
                    .find(|d| d.id == p.object.id)
                    .and_then(|d| d.rotation_basis)
                    .ok_or_else(|| anyhow::anyhow!("Parent rotation mapping is unavailable"))
            })
            .transpose()?;
        Ok(Self {
            parent,
            parent_shape,
            parent_points,
            bone_world,
            rotation_basis,
        })
    }
    pub fn to_model(&self, p: Vec2) -> ModelPoint {
        if let Some(world) = self.bone_world {
            let [x, y] = world.point([p.x.into(), p.y.into()]);
            return ModelPoint {
                x: x as f32,
                y: y as f32,
            };
        }
        let Some(parent) = &self.parent else {
            return ModelPoint { x: p.x, y: p.y };
        };
        if parent.kind == ControlKind::Rotation {
            let [o, ..] = parent.points.as_slice() else {
                return ModelPoint {
                    x: f32::NAN,
                    y: f32::NAN,
                };
            };
            let [x, y] = self.rotation_basis.unwrap();
            ModelPoint {
                x: x.x.mul_add(p.x, y.x * p.y) + o.x,
                y: x.y.mul_add(p.x, y.y * p.y) + o.y,
            }
        } else {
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
        if let Some([x, y]) = self.rotation_basis {
            let before = self.to_model(initial);
            if (desired.x - before.x).hypot(desired.y - before.y) < tolerance {
                return Ok(initial);
            }
            // Invert the untranslated coefficients in f64. A model-space
            // finite difference can round to zero even for a valid rotation.
            let origin = self.parent.as_ref().unwrap().points[0];
            let (dx, dy) = (
                f64::from(desired.x) - f64::from(origin.x),
                f64::from(desired.y) - f64::from(origin.y),
            );
            let (xx, xy, yx, yy) = (
                f64::from(x.x),
                f64::from(x.y),
                f64::from(y.x),
                f64::from(y.y),
            );
            let det = xx * yy - xy * yx;
            ensure!(
                det.is_finite() && det != 0.,
                "The parent deformation is singular at this point"
            );
            let local = Vec2::new(
                ((dx * yy - dy * yx) / det) as f32,
                ((dy * xx - dx * xy) / det) as f32,
            );
            ensure!(
                local.x.is_finite() && local.y.is_finite(),
                "Invalid local position"
            );
            return Ok(local);
        }
        let mut p = initial;
        for _ in 0..24 {
            let a = self.to_model(p);
            let (dx, dy) = (desired.x - a.x, desired.y - a.y);
            if dx.hypot(dy) < tolerance {
                return Ok(p);
            }
            let h = 0.001;
            let x = self.to_model(Vec2::new(p.x + h, p.y));
            let y = self.to_model(Vec2::new(p.x, p.y + h));
            let (xx, xy, yx, yy) = (
                (x.x - a.x) / h,
                (x.y - a.y) / h,
                (y.x - a.x) / h,
                (y.y - a.y) / h,
            );
            let det = xx * yy - xy * yx;
            ensure!(
                det.is_finite() && det.abs() > 1e-8,
                "The parent deformation is singular at this point"
            );
            p.x += (dx * yy - dy * yx) / det;
            p.y += (dy * xx - dx * xy) / det;
            ensure!(p.x.is_finite() && p.y.is_finite(), "Invalid local position");
        }
        bail!("Cannot map this drag through the parent deformation")
    }
}
