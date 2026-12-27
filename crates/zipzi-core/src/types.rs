pub use zipzi_contract::model::{
    Appearance, BlendMode, Canvas, CoordinateSpace, ExportSettings, ImageAsset, ImageContent,
    ModelSetup, PreciseVec2, Status, Vec2, VertexId,
};

pub use zipzi_contract::model::{
    DeformerOriginal, DeformerOriginalAction, DeformerOriginalShape, DeformerOriginalSnapshot,
    DeformerOriginalSource, Part, PartKeyform, SceneKeyform, Transform, WarpSkinning,
    WarpTransform,
};

pub use zipzi_contract::function::{ShapeSamples, ShapeValue, WarpShape};
pub use zipzi_contract::model::Mesh;
pub use zipzi_eval::transform::SceneSamples;

pub use zipzi_contract::model::{MeshConstraint, MeshConstraintKind, MeshMeshing};

pub use zipzi_contract::model::{Parameter, ParameterKind};

pub use zipzi_contract::model::{
    BindingAxis, BindingSample, BlendConstraintMix, BlendShapeBinding, BlendShapeConstraint,
    BlendShapeKeyTable, BlendShapeTargetKind, ConstraintSample, DeltaBoneKeyform, DeltaGlueKeyform,
    DeltaKeyforms, DeltaMeshKeyform, DeltaOffscreenKeyform, DeltaPartKeyform, DeltaWarpKeyform,
    Glue, GlueBinding, GlueKeyform, GlueVertexPair,
};

pub trait BindingAxisEditing: Sized {
    fn new(parameter_id: impl Into<String>, keys: Vec<f32>) -> Self;
    fn set_values(&mut self, values: Vec<f32>);
}
impl BindingAxisEditing for BindingAxis {
    fn new(parameter_id: impl Into<String>, keys: Vec<f32>) -> Self {
        let samples = keys
            .iter()
            .map(|&value| BindingSample {
                id: uuid::Uuid::new_v4().to_string(),
                value,
            })
            .collect();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            parameter_id: parameter_id.into(),
            keys,
            samples,
        }
    }
    fn set_values(&mut self, values: Vec<f32>) {
        assert_eq!(
            values.len(),
            self.samples.len(),
            "Use a grid conversion to change sample count"
        );
        for (sample, &value) in self.samples.iter_mut().zip(&values) {
            sample.value = value;
        }
        self.keys = values;
    }
}
pub use zipzi_contract::model::{
    MeshBinding, MeshCellValue, MeshSamples, Offscreen, OffscreenKeyform,
};

pub use zipzi_eval::composite::{OffscreenLookup, OffscreenView};

pub use zipzi_contract::model::{PartId, SpaceParentId, TransformId};

pub use zipzi_contract::model::SceneTrack;

pub use zipzi_contract::model::SceneBinding;
