//! Stable v48 ownership boundaries. The declared axes and samples are local to
//! the function. The character call supplies controls and the application owns
//! the target. During v48 migration each original binding has one private use.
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
    fn export_port(&self, output_id: &str) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: output_id.into(),
        }
    }
    fn new(
        kind: &str,
        id: String,
        definition: F,
        arguments: BTreeMap<String, String>,
        target: Target,
    ) -> Self {
        Self {
            definition,
            call: Call {
                id: id.clone(),
                function_id: format!("{kind}/{id}"),
                arguments,
            },
            application: Application {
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
                call.arguments[&axis.id].clone()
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

impl FunctionPayload for SceneBinding {
    type Source = ShapeFunction<OrdinaryGrid<PartKeyform>>;
    fn migrated(&self) -> bool {
        matches!(self.track, SceneTrack::Part { .. })
    }

    fn into_source(self) -> Self::Source {
        let SceneTrack::Part {
            target_id,
            mut keyforms,
        } = self.track
        else {
            unreachable!()
        };
        let (axes, inputs) = split_axes(self.axes);
        for form in &mut keyforms {
            form.keys = Vec::new();
        }
        let grid = OrdinaryGrid {
            output_id: "draw_order".into(),
            axes,
            keyforms,
        };
        ShapeFunction::new(
            "scene",
            self.id,
            grid,
            inputs,
            Target::Part {
                part_id: target_id.as_str().to_owned(),
            },
        )
    }

    fn project(source: &Self::Source) -> Self {
        let Target::Part { part_id } = &source.application.target else {
            unreachable!()
        };
        let axes = project_axes(&source.definition.axes, &source.call);
        let mut keyforms = source.definition.keyforms.clone();
        for (slot, form) in keyforms.iter_mut().enumerate() {
            form.keys = coordinates(&axes, slot);
        }
        Self {
            id: source.application.id.clone(),
            axes,
            track: SceneTrack::Part {
                target_id: part_id.clone().into(),
                keyforms,
            },
        }
    }
}

#[derive(Debug)]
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

    fn into_source(self) -> Self::Source {
        let appearance = MappedAppearance {
            output_id: "appearance".into(),
            part_keyform_indices: self.part_keyform_indices,
            keyforms: self.keyforms,
        };
        let target = Target::Offscreen {
            offscreen_id: self.id.clone(),
            part_id: self.part_id,
        };
        OffscreenSource {
            function: ShapeFunction::new("offscreen", self.id, appearance, BTreeMap::new(), target),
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
    pub(crate) fn part_samples(&self, part: &str) -> Option<&[PartKeyform]> {
        let grid = self.part_grid(self.scene_binding_id(part)?)?;
        (!grid.definition.keyforms.is_empty()).then_some(grid.definition.keyforms.as_slice())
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
        self.content.scene_bindings.get(id)?.source()
    }
    pub fn offscreen_function(&self, id: &str) -> Option<&ShapeFunction<MappedAppearance>> {
        Some(&self.content.offscreens.get(id)?.source()?.function)
    }
}
