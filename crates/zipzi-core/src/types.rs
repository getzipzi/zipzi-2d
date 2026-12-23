pub use zipzi_contract::model::{
    Appearance, BlendMode, Canvas, CoordinateSpace, ExportSettings, ImageAsset, ImageContent,
    ModelSetup, PreciseVec2, RotationPose, Status, TransformKind, Vec2, VertexId,
};

pub use zipzi_contract::model::{
    BoneKeyform, DeformerOriginal, DeformerOriginalAction, DeformerOriginalShape,
    DeformerOriginalSnapshot, DeformerOriginalSource, Part, PartKeyform, RotationKeyform,
    RotationTransform, SceneKeyform, Transform, TransformData, WarpKeyform, WarpSkinning,
    WarpTransform,
};

pub use zipzi_contract::model::Mesh;
pub use zipzi_eval::transform::{SceneSample, SceneSamples};

pub use zipzi_contract::model::{MeshConstraint, MeshConstraintKind, MeshMeshing};

pub use zipzi_contract::model::{Parameter, ParameterKind};

pub use zipzi_contract::model::{
    BindingAxis, BindingSample, BlendConstraintMix, BlendShapeBinding, BlendShapeConstraint,
    BlendShapeKeyTable, BlendShapeTargetKind, ConstraintSample, DeltaGlueKeyform, DeltaKeyforms,
    DeltaMeshKeyform, DeltaOffscreenKeyform, DeltaPartKeyform, DeltaRotationKeyform,
    DeltaWarpKeyform, Glue, GlueBinding, GlueKeyform, GlueVertexPair,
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

pub trait SceneTrackEvaluation {
    fn sample(&self, index: usize) -> SceneSample<'_>;
    fn reorder(&mut self, order: &[usize]);
    fn replace(&mut self, slot: usize, form: SceneKeyform) -> Status;
    fn samples(&self) -> impl ExactSizeIterator<Item = SceneSample<'_>>;
}
impl SceneTrackEvaluation for SceneTrack {
    fn sample(&self, index: usize) -> SceneSample<'_> {
        SceneSamples::from(self).sample(index)
    }
    fn reorder(&mut self, order: &[usize]) {
        fn apply<T>(values: &mut Vec<T>, order: &[usize]) {
            let mut old: Vec<_> = values.drain(..).map(Some).collect();
            values.extend(order.iter().map(|&i| old[i].take().unwrap()));
        }
        match self {
            Self::Warp { keyforms, .. } => apply(keyforms, order),
            Self::Rotation { keyforms, .. } => apply(keyforms, order),
            Self::Part { keyforms, .. } => apply(keyforms, order),
            Self::Bone { keyforms, .. } => apply(keyforms, order),
        }
    }
    fn replace(&mut self, slot: usize, form: SceneKeyform) -> Status {
        fn update<T: crate::function::GridRow>(slot: usize, forms: &mut [T], form: T) -> Status {
            if let Some(slot) = forms
                .get_mut(slot)
                .filter(|v| v.samples() == form.samples())
            {
                *slot = form;
                Status::ok()
            } else {
                Status::error("INVALID_KEY_COMBINATION", "No matching keyform")
            }
        }
        match (self, form) {
            (Self::Warp { keyforms, .. }, SceneKeyform::Warp(f)) => update(slot, keyforms, f),
            (Self::Rotation { keyforms, .. }, SceneKeyform::Rotation(f)) => {
                update(slot, keyforms, f)
            }
            (Self::Part { keyforms, .. }, SceneKeyform::Part(f)) => update(slot, keyforms, f),
            (Self::Bone { keyforms, .. }, SceneKeyform::Bone(f)) => update(slot, keyforms, f),
            _ => Status::error("INVALID_KEYFORM_TYPE", "Keyform must match its track"),
        }
    }
    fn samples(&self) -> impl ExactSizeIterator<Item = SceneSample<'_>> {
        (0..self.len()).map(|i| self.sample(i))
    }
}

pub use zipzi_contract::model::SceneBinding;
