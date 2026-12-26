//! Immutable viewport inputs. Parameter poses are evaluated on the render
//! worker, after coalescing. Motion poses arrive from the animation worker.
use super::{OnionAxis, OnionPlan, OnionSample};
use crate::{Editor, ObjectKind, ObjectRef, ObjectStateIndex};
use std::{collections::HashSet, sync::Arc};
use zipzi_core::{
    DrawableFrame, PreviewValues, Vec2,
    preview::{CharacterExclusions, PreviewState},
    skeleton::BoneWorld,
    state::DocumentState,
};

pub(crate) const CACHE_LIMIT: usize = 2 * super::OnionSettings::MAX_COUNT as usize;

#[derive(Clone, Debug)]
pub struct OnionLayer {
    pub sample: OnionSample,
    pub frame: Arc<DrawableFrame>,
    pub model_opacity: f32,
    pub bones: Arc<[(String, Vec2, Vec2)]>,
}

pub(crate) fn bone_line(id: &str, world: &BoneWorld, length: f32) -> (String, Vec2, Vec2) {
    let [x, y] = world.origin;
    let [dx, dy] = world.x_axis;
    (
        id.into(),
        Vec2::new(x as f32, y as f32),
        Vec2::new(x as f32 + dx as f32 * length, y as f32 + dy as f32 * length),
    )
}

#[derive(Clone)]
pub struct OnionPreview {
    pub plan: Arc<OnionPlan>,
    source: Source,
    states: Arc<ObjectStateIndex>,
    isolation: Option<Arc<HashSet<ObjectRef>>>,
}

impl std::fmt::Debug for OnionPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnionPreview")
            .field("axis", &self.plan.axis)
            .field("samples", &self.plan.samples)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
enum Source {
    Parameter(Arc<ParameterSource>),
    Animation(Arc<[OnionLayer]>),
}

struct ParameterSource {
    model: DocumentState,
    source: zipzi_sdk::QuerySource,
    values: PreviewValues,
    slice: PreviewValues,
    exclusions: CharacterExclusions,
}

impl OnionPreview {
    /// Camera-only changes reuse the compiled render model. Guides have
    /// constant screen width, so their geometry must follow the camera.
    pub fn same_images(&self, other: &Self) -> bool {
        if self.plan.settings.guides()
            || !Arc::ptr_eq(&self.states, &other.states)
            || self.isolation != other.isolation
        {
            return false;
        }
        match (&self.source, &other.source) {
            (Source::Animation(a), Source::Animation(b)) => {
                Arc::ptr_eq(a, b) && Arc::ptr_eq(&self.plan, &other.plan)
            }
            (Source::Parameter(a), Source::Parameter(b)) => {
                self.plan.settings == other.plan.settings
                    && self.plan.axis == other.plan.axis
                    && self.plan.samples == other.plan.samples
                    && self.plan.affected == other.plan.affected
                    && a.source == b.source
                    && a.model.content_id() == b.model.content_id()
                    && a.values == b.values
                    && a.slice == b.slice
                    && a.exclusions == b.exclusions
            }
            _ => false,
        }
    }

    pub(crate) fn animation(
        plan: Arc<OnionPlan>,
        states: Arc<ObjectStateIndex>,
        layers: Vec<OnionLayer>,
    ) -> Self {
        Self {
            plan,
            source: Source::Animation(layers.into()),
            states,
            isolation: None,
        }
    }

    pub(crate) fn isolate(&mut self, scope: Arc<HashSet<ObjectRef>>) {
        self.isolation = Some(scope);
    }

    pub fn includes(&self, kind: ObjectKind, id: &str) -> bool {
        if !self.plan.includes(kind, id) {
            return false;
        }
        let object = ObjectRef::new(kind, id);
        self.isolation.as_ref().is_none_or(|s| s.contains(&object))
            && self.states.state(&object).visible()
    }

    pub fn warp_columns(&self, id: &str) -> Option<usize> {
        self.plan.widths.get(id).copied()
    }
}

impl Editor {
    pub(crate) fn modeling_onion(&self, binding: crate::ViewportBinding) -> Option<OnionPreview> {
        let doc = self.document()?;
        if !doc.onion.settings.draws()
            || self.edit_target() != crate::EditTarget::Character
            || self
                .active_session()?
                .modeling
                .tools
                .manual_uv_plane(binding.viewport)
        {
            return None;
        }
        let plan = self.onion_plan(None)?;
        let view = doc.view();
        let source = ParameterSource {
            model: view.model().clone(),
            source: view.source(),
            values: doc.session.preview_values().clone(),
            slice: doc.session.preview.shape_slice().clone(),
            exclusions: doc.session.preview.character_exclusions().clone(),
        };
        Some(OnionPreview {
            plan: Arc::new(plan),
            source: Source::Parameter(Arc::new(source)),
            states: view.object_state_index(),
            isolation: self.onion_scope(binding),
        })
    }
}

#[derive(Default)]
pub struct OnionCache {
    previous: Option<(String, Arc<ParameterSource>)>,
    layers: Vec<OnionLayer>,
}

impl OnionCache {
    pub fn clear(&mut self) {
        self.previous = None;
        self.layers.clear();
    }

    pub fn layers(&mut self, preview: &OnionPreview) -> Vec<OnionLayer> {
        let source = match &preview.source {
            Source::Animation(layers) => {
                self.clear();
                return layers.to_vec();
            }
            Source::Parameter(source) => source,
        };
        let OnionAxis::Parameter(input) = &preview.plan.axis else {
            return vec![];
        };
        let mut evaluator = None;
        let mut layers = Vec::new();
        let reusable = self.previous.as_ref().is_some_and(|(axis, old)| {
            axis == input
                && old.source == source.source
                && old.model.content_id() == source.model.content_id()
                && old.exclusions == source.exclusions
                && old.slice.contains_key(input) == source.slice.contains_key(input)
                && if source.slice.contains_key(input) {
                    old.values == source.values && equal_except(&old.slice, &source.slice, input)
                } else {
                    old.slice == source.slice && equal_except(&old.values, &source.values, input)
                }
        });
        for &sample in &preview.plan.samples {
            let cached = self
                .layers
                .iter()
                .find(|l| reusable && l.sample.position == sample.position);
            let layer = if let Some(layer) = cached {
                OnionLayer {
                    sample,
                    ..layer.clone()
                }
            } else {
                let eval = evaluator.get_or_insert_with(PreviewState::with_rig_pose);
                let mut values = source.values.clone();
                let mut slice = source.slice.clone();
                if let Some(x) = slice.get_mut(input) {
                    *x = sample.position;
                } else {
                    values.insert(input.clone(), sample.position);
                }
                eval.set_character_exclusions(source.exclusions.clone());
                eval.set_shape_slice(slice);
                let model = &source.model;
                if eval.replace(model, 0, values).is_err() {
                    continue;
                }
                let Ok(frame) = eval.frame(model, 0) else {
                    continue;
                };
                let mut bones = Vec::new();
                if let (Some(pose), Some(rig)) = (eval.rig_pose(), model.rig()) {
                    for (b, world) in rig.bones.iter().zip(&pose.worlds) {
                        bones.push(bone_line(&b.id, world, b.length));
                    }
                }
                OnionLayer {
                    sample,
                    frame,
                    model_opacity: 1.,
                    bones: bones.into(),
                }
            };
            layers.push(layer);
        }
        self.previous = Some((input.clone(), source.clone()));
        self.layers = layers.iter().take(CACHE_LIMIT).cloned().collect();
        for layer in &mut layers {
            layer.frame = preview.states.viewport_frame(&layer.frame);
        }
        layers
    }
}

fn equal_except(a: &PreviewValues, b: &PreviewValues, input: &str) -> bool {
    a.iter().all(|(k, v)| k == input || b.get(k) == Some(v))
        && b.keys().all(|k| k == input || a.contains_key(k))
}
