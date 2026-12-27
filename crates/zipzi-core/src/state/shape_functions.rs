//! Axes and samples belong to the definition. The character call supplies
//! controls and the application owns the target.
use super::*;
use crate::function::{
    Application, Call, Export, GridAxis, MappedAppearance, OrdinaryGrid, PropertyPorts,
    SampleTable, Sampling, Target,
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
                weight: None,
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
pub(super) fn coordinates(axes: &[BindingAxis], slot: usize) -> Vec<f32> {
    crate::function::GridLayout::new(axes)
        .coordinates_at(slot)
        .map(|(_, s)| s.value)
        .collect()
}

/// Each scene function has a typed output. The same binding ID identifies its
/// use through edits, including operations that change the axes or the parent.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneFunction {
    Part(ShapeFunction<OrdinaryGrid<PartKeyform>>),
    Properties(PropertyFunction),
}
impl SceneFunction {
    pub fn application(&self) -> &Application {
        match self {
            Self::Part(f) => &f.application,
            Self::Properties(f) => &f.application,
        }
    }
    pub fn call(&self) -> &Call {
        match self {
            Self::Part(f) => &f.call,
            Self::Properties(f) => &f.call,
        }
    }
    pub(crate) fn layout(&self) -> crate::evaluation::SceneLayout<'_> {
        use crate::evaluation::{GridAxes, SceneLayout};
        let (target, bone) = match &self.application().target {
            Target::Part { part_id } => (part_id.as_str(), false),
            Target::ShapeDomain { target, .. } => {
                (target.as_str(), matches!(target, SpaceParentId::Bone(_)))
            }
            _ => unreachable!("validated scene target"),
        };
        let axes = match self {
            Self::Part(f) => GridAxes::Function(&f.definition.table.axes, &f.call),
            Self::Properties(f) => GridAxes::Function(&f.definition.axes, &f.call),
        };
        SceneLayout { target, bone, axes }
    }
    pub(super) fn samples(&self) -> SceneSamples<'_> {
        match self {
            Self::Part(f) => SceneSamples::Part(&f.definition.table.rows),
            Self::Properties(f) => SceneSamples::Properties(zipzi_eval::shape::ShapeColumns {
                domain: matches!(
                    f.application.target,
                    Target::ShapeDomain { enable: true, .. }
                ),
                ports: &f.ports.0,
                outputs: &f.definition.outputs,
            }),
        }
    }
}
impl FunctionPayload for SceneBinding {
    type Source = SceneFunction;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let (axes, inputs) = split_axes(self.axes);
        match self.track {
            SceneTrack::Part {
                target_id,
                mut keyforms,
            } => {
                for k in &mut keyforms {
                    k.keys.clear();
                }
                let old = match previous.as_deref() {
                    Some(SceneFunction::Part(f)) => Some(f),
                    _ => None,
                };
                let grid = OrdinaryGrid {
                    output_id: old
                        .map_or_else(|| "draw_order".into(), |f| f.definition.output_id.clone()),
                    table: crate::function::Grid {
                        axes,
                        rows: keyforms,
                    },
                };
                SceneFunction::Part(ShapeFunction::new(
                    old,
                    "scene",
                    self.id,
                    grid,
                    inputs,
                    Target::Part {
                        part_id: target_id.as_str().to_owned(),
                    },
                ))
            }
            SceneTrack::Properties(s) => {
                let old = match previous.as_deref() {
                    Some(SceneFunction::Properties(f)) => Some(f),
                    _ => None,
                };
                let axes = old
                    .filter(|f| *f.definition.axes == axes)
                    .map_or_else(|| Arc::new(axes), |f| f.definition.axes.clone());
                let definition = SampleTable {
                    axes,
                    sampling: Sampling::Ordinary,
                    outputs: s.outputs,
                };
                let call = Call {
                    id: self.id.clone(),
                    weights: None,
                    function_id: old.map_or_else(
                        || format!("scene/{}", self.id),
                        |f| f.call.function_id.clone(),
                    ),
                    arguments: inputs.into_iter().map(|(k, v)| (k, v.into())).collect(),
                };
                let application = Application {
                    id: self.id.clone(),
                    output_id: self.id,
                    weight: None,
                    target: Target::ShapeDomain {
                        target: s.target,
                        enable: s.domain,
                    },
                };
                SceneFunction::Properties(PropertyFunction {
                    call,
                    application,
                    definition,
                    ports: PropertyPorts(s.ports),
                })
            }
        }
    }
    fn project(source: &Self::Source) -> Self {
        let id = source.application().id.clone();
        match (source, &source.application().target) {
            (SceneFunction::Part(f), Target::Part { part_id }) => {
                let axes = project_axes(&f.definition.table.axes, &f.call);
                let mut keyforms = f.definition.table.rows.clone();
                for (i, k) in keyforms.iter_mut().enumerate() {
                    k.keys = coordinates(&axes, i);
                }
                Self {
                    id,
                    axes,
                    track: SceneTrack::Part {
                        target_id: part_id.clone().into(),
                        keyforms,
                    },
                }
            }
            (SceneFunction::Properties(f), Target::ShapeDomain { target, enable }) => Self {
                id,
                axes: project_axes(&f.definition.axes, &f.call),
                track: SceneTrack::Properties(ShapeSamples {
                    target: target.clone(),
                    domain: *enable,
                    ports: f.ports.0.clone(),
                    outputs: f.definition.outputs.clone(),
                }),
            },
            _ => unreachable!("validated scene target"),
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
    pub(crate) fn scene_samples(&self, binding: &str) -> Option<SceneSamples<'_>> {
        let source = self.scene_function(binding)?;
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
    pub fn property_group(&self, key: &crate::function::PropertyKey) -> Option<&PropertyFunction> {
        if key.shape_field().is_some() {
            return self.property_table(&self.binding_for_property(key)?.id);
        }
        self.mesh_shape_for_target(key.object()?)
    }

    pub fn property_table(&self, id: &str) -> Option<&PropertyFunction> {
        self.mesh_shape(id)
            .or_else(|| match self.scene_function(id)? {
                SceneFunction::Properties(f) => Some(f),
                SceneFunction::Part(_) => None,
            })
    }

    pub fn scene_function(&self, id: &str) -> Option<&SceneFunction> {
        self.content.scene_bindings.get(id)?.source()
    }
    pub fn offscreen_function(&self, id: &str) -> Option<&ShapeFunction<MappedAppearance>> {
        Some(&self.content.offscreens.get(id)?.source()?.function)
    }
}
