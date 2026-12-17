//! Axes and samples belong to the definition. The character call supplies
//! controls and the application owns the target.
use super::*;
use crate::function::{
    Application, Call, Export, GridAxis, MappedAppearance, OrdinaryGrid, Target,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeFunction<F> {
    pub definition: F,
    pub call: Call,
    pub application: Application,
}

impl<F> ShapeFunction<F> {
    pub(super) fn export_port(&self, output_id: &str) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: output_id.into(),
        }
    }
    pub(super) fn new(
        previous: Option<&Self>,
        kind: &str,
        id: String,
        definition: F,
        arguments: BTreeMap<String, String>,
        target: Target,
    ) -> Self {
        Self {
            definition,
            call: Call {
                weights: None,
                id: id.clone(),
                function_id: previous.map_or_else(
                    || format!("{kind}/{id}"),
                    |old| old.call.function_id.clone(),
                ),
                arguments: arguments
                    .into_iter()
                    .map(|(id, input)| (id, input.into()))
                    .collect(),
            },
            application: Application {
                rotation_weight: None,
                control: None,
                id: id.clone(),
                output_id: id,
                target,
            },
        }
    }
}

impl<K> ShapeFunction<OrdinaryGrid<K>> {
    pub fn export(&self) -> Export {
        self.export_port(&self.definition.output_id)
    }
}

impl ShapeFunction<MappedAppearance> {
    pub fn export(&self) -> Export {
        self.export_port(&self.definition.output_id)
    }
}

pub(super) fn split_axes(axes: Vec<BindingAxis>) -> (Vec<GridAxis>, BTreeMap<String, String>) {
    let mut inputs = BTreeMap::new();
    let axes = axes
        .into_iter()
        .map(|axis| {
            let unassigned = axis.parameter_id.is_empty();
            if !unassigned {
                inputs.insert(axis.id.clone(), axis.parameter_id);
            }
            GridAxis {
                id: axis.id,
                samples: axis.samples,
                unassigned,
            }
        })
        .collect();
    (axes, inputs)
}

pub(super) fn project_axes(axes: &[GridAxis], call: &Call) -> Vec<BindingAxis> {
    axes.iter()
        .map(|axis| BindingAxis {
            id: axis.id.clone(),
            parameter_id: if axis.unassigned {
                String::new()
            } else {
                call.arguments[&axis.id]
                    .input()
                    .expect("projected binding input")
                    .to_owned()
            },
            keys: axis.samples.iter().map(|s| s.value).collect(),
            samples: axis.samples.clone(),
        })
        .collect()
}

/// Reconstruct display coordinates in grid order. IDs, not these floats, are
/// the source of truth. Admission has already checked the Cartesian product.
pub(super) fn coordinates(axes: &[BindingAxis], mut slot: usize) -> Vec<f32> {
    axes.iter()
        .filter(|axis| !axis.parameter_id.is_empty())
        .map(|axis| {
            let key = axis.keys[slot % axis.keys.len()];
            slot /= axis.keys.len();
            key
        })
        .collect()
}

/// Each scene function has a typed output. The same binding ID identifies its
/// use through edits, including operations that change the axes or the parent.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneFunction {
    Part(ShapeFunction<OrdinaryGrid<PartKeyform>>),
    Warp(ShapeFunction<OrdinaryGrid<WarpKeyform>>),
    Rotation(ShapeFunction<OrdinaryGrid<RotationKeyform>>),
    Bone(ShapeFunction<OrdinaryGrid<BoneKeyform>>),
}

impl SceneFunction {
    pub fn application(&self) -> &Application {
        match self {
            Self::Part(f) => &f.application,
            Self::Warp(f) => &f.application,
            Self::Rotation(f) => &f.application,
            Self::Bone(f) => &f.application,
        }
    }

    pub(crate) fn layout(&self) -> crate::evaluation::SceneLayout<'_> {
        use crate::evaluation::{GridAxes, SceneLayout};
        let target = match &self.application().target {
            Target::Part { part_id } => part_id,
            Target::Warp { transform_id } | Target::Rotation { transform_id } => transform_id,
            Target::Bone { bone_id } => bone_id,
            _ => unreachable!("validated scene function target"),
        };
        let axes = match self {
            Self::Part(f) => GridAxes::Function(&f.definition.axes, &f.call),
            Self::Warp(f) => GridAxes::Function(&f.definition.axes, &f.call),
            Self::Rotation(f) => GridAxes::Function(&f.definition.axes, &f.call),
            Self::Bone(f) => GridAxes::Function(&f.definition.axes, &f.call),
        };
        SceneLayout {
            target,
            bone: matches!(self, Self::Bone(_)),
            axes,
        }
    }

    pub(super) fn samples(&self) -> SceneSamples<'_> {
        match self {
            Self::Part(f) => SceneSamples::Part(&f.definition.keyforms),
            Self::Warp(f) => SceneSamples::Warp(&f.definition.keyforms),
            Self::Rotation(f) => SceneSamples::Rotation(&f.definition.keyforms),
            Self::Bone(f) => SceneSamples::Bone(&f.definition.keyforms),
        }
    }
}

impl FunctionPayload for SceneBinding {
    type Source = SceneFunction;

    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let (axes, inputs) = split_axes(self.axes);
        macro_rules! publish {
            ($kind:ident, $output:literal, $forms:ident, $target:expr) => {{
                for form in &mut $forms {
                    form.keys = Vec::new();
                }
                let old = match previous.as_deref() {
                    Some(SceneFunction::$kind(f)) => Some(f),
                    _ => None,
                };
                let grid = OrdinaryGrid {
                    output_id: old
                        .map_or_else(|| $output.into(), |f| f.definition.output_id.clone()),
                    axes,
                    keyforms: $forms,
                };
                SceneFunction::$kind(ShapeFunction::new(
                    old, "scene", self.id, grid, inputs, $target,
                ))
            }};
        }
        match self.track {
            SceneTrack::Part {
                target_id,
                mut keyforms,
            } => publish!(
                Part,
                "draw_order",
                keyforms,
                Target::Part {
                    part_id: target_id.as_str().to_owned()
                }
            ),
            SceneTrack::Warp {
                target_id,
                mut keyforms,
            } => publish!(
                Warp,
                "warp",
                keyforms,
                Target::Warp {
                    transform_id: target_id.as_str().to_owned()
                }
            ),
            SceneTrack::Rotation {
                target_id,
                mut keyforms,
            } => publish!(
                Rotation,
                "rotation",
                keyforms,
                Target::Rotation {
                    transform_id: target_id.as_str().to_owned()
                }
            ),
            SceneTrack::Bone {
                target_id,
                mut keyforms,
            } => publish!(Bone, "local", keyforms, Target::Bone { bone_id: target_id }),
        }
    }

    fn project(source: &Self::Source) -> Self {
        macro_rules! project {
            ($f:ident, $kind:ident, $target:expr) => {{
                let axes = project_axes(&$f.definition.axes, &$f.call);
                let mut keyforms = $f.definition.keyforms.clone();
                for (slot, form) in keyforms.iter_mut().enumerate() {
                    form.keys = coordinates(&axes, slot);
                }
                Self {
                    id: $f.application.id.clone(),
                    axes,
                    track: SceneTrack::$kind {
                        target_id: $target,
                        keyforms,
                    },
                }
            }};
        }
        match (source, &source.application().target) {
            (SceneFunction::Part(f), Target::Part { part_id }) => {
                project!(f, Part, part_id.clone().into())
            }
            (SceneFunction::Warp(f), Target::Warp { transform_id }) => {
                project!(f, Warp, transform_id.clone().into())
            }
            (SceneFunction::Rotation(f), Target::Rotation { transform_id }) => {
                project!(f, Rotation, transform_id.clone().into())
            }
            (SceneFunction::Bone(f), Target::Bone { bone_id }) => {
                project!(f, Bone, bone_id.clone())
            }
            _ => unreachable!("validated scene function target"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct OffscreenSource {
    pub(super) function: ShapeFunction<MappedAppearance>,
    pub(super) runtime_id: String,
    pub(super) name: String,
    pub(super) enabled: bool,
    pub(super) blend_mode: u32,
    pub(super) flags: u8,
    pub(super) masks: Vec<String>,
}

impl FunctionPayload for Offscreen {
    type Source = OffscreenSource;

    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let old = previous.as_ref().map(|s| &s.function);
        let appearance = MappedAppearance {
            output_id: old.map_or_else(|| "appearance".into(), |f| f.definition.output_id.clone()),
            part_keyform_indices: self.part_keyform_indices,
            keyforms: self.keyforms,
        };
        let target = Target::Offscreen {
            offscreen_id: self.id.clone(),
            part_id: self.part_id,
        };
        OffscreenSource {
            function: ShapeFunction::new(
                old,
                "offscreen",
                self.id,
                appearance,
                BTreeMap::new(),
                target,
            ),
            runtime_id: self.runtime_id,
            name: self.name,
            enabled: self.enabled,
            blend_mode: self.blend_mode,
            flags: self.flags,
            masks: self.masks,
        }
    }

    fn project(source: &Self::Source) -> Self {
        let Target::Offscreen {
            offscreen_id,
            part_id,
        } = &source.function.application.target
        else {
            unreachable!()
        };
        Self {
            id: offscreen_id.clone(),
            runtime_id: source.runtime_id.clone(),
            name: source.name.clone(),
            part_id: part_id.clone(),
            enabled: source.enabled,
            blend_mode: source.blend_mode,
            flags: source.flags,
            masks: source.masks.clone(),
            part_keyform_indices: source.function.definition.part_keyform_indices.clone(),
            keyforms: source.function.definition.keyforms.clone(),
        }
    }
}

impl DocumentState {
    pub(crate) fn scene_samples(&self, target: &str) -> Option<SceneSamples<'_>> {
        let source = self.scene_function(self.scene_binding_id(target)?)?;
        Some(source.samples()).filter(|s| !s.is_empty())
    }

    pub(crate) fn offscreen_view(&self, id: &str) -> Option<OffscreenView<'_>> {
        let source = self.content.offscreens.get(id)?.source()?;
        let Target::Offscreen {
            offscreen_id,
            part_id,
        } = &source.function.application.target
        else {
            return None;
        };
        Some(OffscreenView {
            id: offscreen_id,
            runtime_id: &source.runtime_id,
            part_id,
            enabled: source.enabled,
            flags: source.flags,
            blend_mode: source.blend_mode,
            masks: &source.masks,
            part_keyform_indices: &source.function.definition.part_keyform_indices,
            keyforms: &source.function.definition.keyforms,
        })
    }

    pub fn part_grid(&self, id: &str) -> Option<&ShapeFunction<OrdinaryGrid<PartKeyform>>> {
        match self.scene_function(id)? {
            SceneFunction::Part(f) => Some(f),
            _ => None,
        }
    }
    pub fn scene_function(&self, id: &str) -> Option<&SceneFunction> {
        self.content.scene_bindings.get(id)?.source()
    }
    pub fn offscreen_function(&self, id: &str) -> Option<&ShapeFunction<MappedAppearance>> {
        Some(&self.content.offscreens.get(id)?.source()?.function)
    }
}
