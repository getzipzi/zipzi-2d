//! Fixed authoring target for one pointer gesture. Selection and evaluated pixels
//! never become implicit write destinations during a drag.
mod space;
use crate::document::CanvasSample;
use crate::runtime_host::HostedDraft;
use crate::{CanvasScene, Document, ModelPoint, ObjectKind, ObjectRef};
use anyhow::{Result, bail, ensure};
pub(crate) use space::ControlSpace;
use zipzi_core::{Mesh, MeshBinding, SceneBinding, SceneTrack, Transform, Vec2};
use zipzi_core::{SceneTrackEvaluation, WarpBezierEvaluation};

fn keyform_edit_hint(
    doc: &zipzi_core::state::DocumentState,
    parameters: &zipzi_core::PreviewValues,
    axes: &[zipzi_core::BindingAxis],
) -> String {
    let active: Vec<_> = axes.iter().filter(|a| !a.parameter_id.is_empty()).collect();
    let off_keys: Vec<_> = active
        .iter()
        .copied()
        .filter(|axis| {
            zipzi_core::evaluation::stored_keyform_slot(
                doc,
                parameters,
                std::slice::from_ref(*axis),
            )
            .is_none()
        })
        .collect();
    // If each axis is at a key but the combination is missing, identify all
    // binding axes rather than suggesting that no parameter needs adjusting.
    let targets = if off_keys.is_empty() {
        &active
    } else {
        &off_keys
    };
    let names = targets
        .iter()
        .map(|axis| {
            let id = axis.parameter_id.as_str();
            let name = doc.parameter(id).map_or(id, |p| {
                if !p.name.trim().is_empty() {
                    p.name.as_str()
                } else if !p.runtime_id.is_empty() {
                    p.runtime_id.as_str()
                } else {
                    id
                }
            });
            match parameters.get(id) {
                Some(v) => format!("\"{name}\" ({v})"),
                None => format!("\"{name}\""),
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("Set {names} to stored keyform values before editing this object")
}

#[cfg(test)]
mod hint_tests {
    use super::keyform_edit_hint;
    use zipzi_core::{BindingAxis, BindingAxisEditing, Canvas, Parameter, PreviewValues};

    #[test]
    fn keyform_hint_names_only_parameters_away_from_keys() -> anyhow::Result<()> {
        let ids = [
            uuid::Uuid::new_v4().to_string(),
            uuid::Uuid::new_v4().to_string(),
        ];
        let mut session = crate::test_sdk::fixture_session(
            &uuid::Uuid::new_v4().to_string(),
            Canvas::new(256., 256., Default::default(), 1.),
        )?;
        crate::test_sdk::publish_fixture(&mut session, "Hint parameters", |edit| {
            for (id, name, runtime) in [
                (&ids[0], "Angle X", "ParamAngleX"),
                (&ids[1], "", "ParamAngleY"),
            ] {
                edit.create_parameter(Parameter {
                    id: id.clone(),
                    name: name.into(),
                    runtime_id: runtime.into(),
                    minimum: 0.,
                    maximum: 1.,
                    default_value: 0.,
                    ..Default::default()
                })?;
            }
            Ok(())
        })?;
        let axes: Vec<_> = ids
            .iter()
            .map(|id| BindingAxis::new(id.clone(), vec![0., 1.]))
            .collect();
        let mut parameters = PreviewValues::from([(ids[0].clone(), 0.5), (ids[1].clone(), 0.)]);
        let hint = keyform_edit_hint(session.snapshot().document(), &parameters, &axes);
        assert!(hint.contains("\"Angle X\" (0.5)"));
        assert!(!hint.contains("ParamAngleY"));
        parameters.insert(ids[1].clone(), 0.25);
        let hint = keyform_edit_hint(session.snapshot().document(), &parameters, &axes);
        assert!(hint.contains("\"Angle X\" (0.5)"));
        assert!(hint.contains("\"ParamAngleY\" (0.25)"));
        parameters.insert(ids[0].clone(), 0.);
        parameters.insert(ids[1].clone(), 0.);
        let hint = keyform_edit_hint(session.snapshot().document(), &parameters, &axes);
        assert!(hint.contains("Angle X") && hint.contains("ParamAngleY"));
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ControlScope {
    Whole,
    Selected,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ControlChange {
    Translate(crate::ModelVector),
    Transform {
        scope: ControlScope,
        pivot: ModelPoint,
        scale: [f32; 2],
        radians: f32,
        axes: f32,
        translation: crate::ModelVector,
    },
    Rotation {
        angle: f32,
        scale: f32,
        translation: crate::ModelVector,
    },
    MoveAll(crate::ModelVector),
}

impl ControlChange {
    pub(crate) fn apply_to(self, p: ModelPoint) -> ModelPoint {
        match self {
            Self::Translate(d) | Self::MoveAll(d) | Self::Rotation { translation: d, .. } => {
                ModelPoint {
                    x: p.x + d.x,
                    y: p.y + d.y,
                }
            }
            Self::Transform {
                pivot,
                scale,
                radians,
                axes,
                translation,
                ..
            } => {
                let radians = (radians + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let radians = if radians.abs() < 1e-6 { 0. } else { radians };
                if radians == 0.
                    && scale == [1., 1.]
                    && translation == crate::ModelVector::default()
                {
                    return p;
                }
                let (a, b) = axes.sin_cos();
                let dx = p.x - pivot.x;
                let dy = p.y - pivot.y;
                let x = (dx * b + dy * a) * scale[0];
                let y = (-dx * a + dy * b) * scale[1];
                let (s, c) = (axes + radians).sin_cos();
                ModelPoint {
                    x: pivot.x + x * c - y * s + translation.x,
                    y: pivot.y + x * s + y * c + translation.y,
                }
            }
        }
    }
    pub(crate) fn moves_all(self) -> bool {
        !matches!(
            self,
            Self::Translate(_)
                | Self::Transform {
                    scope: ControlScope::Selected,
                    ..
                }
        )
    }
}

#[derive(Clone)]
pub(crate) enum EditOriginal {
    Mesh(Mesh),
    Transform(Transform),
    MeshBinding(MeshBinding),
    Deform {
        application: String,
        definition: String,
        output: String,
        samples: std::collections::BTreeMap<String, String>,
        offsets: Vec<zipzi_core::skeleton::MeshVertexOffset>,
    },
    BlendBinding(zipzi_core::BlendShapeBinding),
    SceneBinding(SceneBinding),
    Batch(Vec<EditOriginal>),
}
impl EditOriginal {
    fn restore(&self, edit: &mut zipzi_sdk::Commands<'_>) -> Result<()> {
        match self {
            Self::Deform {
                application,
                samples,
                offsets,
                ..
            } => edit.edit_function(zipzi_core::function::FunctionEdit::SetDeformCell {
                id: application.clone(),
                samples: samples.clone(),
                offsets: offsets.clone(),
            })?,
            Self::Mesh(v) => edit.replace_mesh(v.clone())?,
            Self::Transform(v) => edit.replace_transform(v.clone())?,
            Self::MeshBinding(v) => edit.replace_binding(v.clone())?,
            Self::SceneBinding(v) => edit.replace_scene_binding(v.clone())?,
            Self::BlendBinding(v) => edit.replace_blend_binding(v.clone())?,
            Self::Batch(v) => {
                for original in v {
                    original.restore(edit)?;
                }
            }
        }
        Ok(())
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Deform { application, .. } => application,
            Self::Mesh(m) => &m.id,
            Self::Transform(t) => &t.id,
            Self::MeshBinding(b) => &b.id,
            Self::BlendBinding(b) => &b.id,
            Self::SceneBinding(b) => &b.id,
            Self::Batch(v) => v[0].id(),
        }
    }
    pub fn unchanged(&self, doc: &zipzi_core::state::DocumentState) -> bool {
        match self {
            Self::Deform {
                definition,
                output,
                samples,
                offsets,
                ..
            } => {
                let Some(zipzi_core::function::FunctionDef::Table(g)) =
                    doc.function_definition(definition)
                else {
                    return false;
                };
                let Some(values) = g.offsets(output) else {
                    return false;
                };
                zipzi_core::function::GridLayout::new(&g.axes)
                    .resolve_address(samples, values.len())
                    .is_ok_and(|i| *values[i] == *offsets)
            }
            Self::Mesh(v) => doc.mesh(&v.id) == Some(v),
            Self::Transform(v) => doc.transform(&v.id) == Some(v),
            Self::MeshBinding(v) => doc.binding(&v.id) == Some(v),
            Self::BlendBinding(v) => doc.blend_binding(&v.id) == Some(v),
            Self::SceneBinding(v) => doc.scene_binding(&v.id) == Some(v),
            Self::Batch(v) => v.iter().all(|b| b.unchanged(doc)),
        }
    }
}
#[derive(Clone)]
pub(crate) struct ControlEdit {
    /// Soft selection acts in evaluated canvas space, before parent/glue inversion.
    pub point_weights: std::collections::HashMap<u32, f32>,
    pub object: ObjectRef,
    pub original: EditOriginal,
    pub ids: Vec<u32>,
    pub positions: Vec<Vec2>,
    pub space: ControlSpace,
    target: ControlTarget,
    pub(crate) kept_children: Option<EditOriginal>,
}
#[derive(Clone)]
enum ControlTarget {
    Mesh {
        edit: crate::mesh_edit::MeshEdit,
        slot: Option<usize>,
    },
    Warp {
        edit: Box<WarpEdit>,
        slot: Option<usize>,
    },
    Rotation {
        slot: Option<usize>,
    },
}

enum MeshSource<'a> {
    Sample(CanvasSample),
    Deform(EditOriginal),
    Base,
    Keyform(&'a MeshBinding, usize),
    BlendShape(&'a zipzi_core::BlendShapeBinding, usize, f32),
}

fn sampled_mesh<'a>(
    doc: &'a zipzi_core::state::DocumentState,
    object: &ObjectRef,
    sample: &CanvasSample,
) -> Result<MeshSource<'a>> {
    if let CanvasSample::Cell(cell) = sample
        && cell.row().kind == crate::ParameterGridKind::Deform
    {
        let row = cell.row();
        let samples = cell
            .coordinates()
            .iter()
            .map(|c| (c.axis.clone(), c.sample.clone()))
            .collect();
        let Some(zipzi_core::function::FunctionDef::Table(grid)) =
            doc.function_definition(&row.definition)
        else {
            bail!("Missing Deform grid")
        };
        let values = grid
            .offsets(&row.output)
            .ok_or_else(|| anyhow::anyhow!("Missing deformation output"))?;
        let index = zipzi_core::function::GridLayout::new(&grid.axes)
            .resolve_address(&samples, values.len())?;
        return Ok(MeshSource::Deform(EditOriginal::Deform {
            application: row.binding.clone(),
            definition: row.definition.clone(),
            samples,
            output: row.output.clone(),
            offsets: (*values[index]).clone(),
        }));
    }
    let binding = doc
        .binding_for_mesh(&object.id)
        .ok_or_else(|| anyhow::anyhow!("Missing shape binding"))?;
    let index = sample.ordinary_slot(doc)?;
    Ok(MeshSource::Keyform(binding, index))
}

fn sampled_deformer<'a>(
    doc: &'a zipzi_core::state::DocumentState,
    transform: &'a Transform,
    object: &ObjectRef,
    sample: &CanvasSample,
) -> Result<ResolvedControl<'a>> {
    let binding = doc
        .binding_for_scene(&object.id)
        .ok_or_else(|| anyhow::anyhow!("Missing deformer binding"))?;
    Ok(ResolvedControl::Deformer(
        transform,
        Some((binding, sample.ordinary_slot(doc)?)),
    ))
}

enum ResolvedControl<'a> {
    Mesh(&'a Mesh, MeshSource<'a>),
    PendingDeformer(&'a Transform, CanvasSample),
    Deformer(&'a Transform, Option<(&'a SceneBinding, usize)>),
}

fn resolve_target<'a>(
    document: &Document,
    doc: &'a zipzi_core::state::DocumentState,
    scene: &CanvasScene,
    object: &ObjectRef,
) -> Result<ResolvedControl<'a>> {
    // Resolve once for the capability overlay and again for the actual drag.
    // A missing binding must never turn a character edit into a base edit.
    let check_destination = |base: bool| -> Result<()> {
        use crate::timeline::TargetMode as T;
        match (document.tabs.mode, base) {
            (T::Setup, true) => Ok(()),
            (T::Function, false) if document.character_axis_active() => Ok(()),
            (_, true) => bail!("Enter Setup to edit the base shape"),
            _ => bail!("Open a character axis to edit the keyform"),
        }
    };
    let active = |axes: &[zipzi_core::BindingAxis]| axes.iter().any(|a| !a.parameter_id.is_empty());
    let slot = |axes: &[zipzi_core::BindingAxis]| {
        zipzi_core::evaluation::stored_keyform_slot(doc, scene.parameter_values(), axes).ok_or_else(
            || anyhow::anyhow!("{}", keyform_edit_hint(doc, scene.parameter_values(), axes)),
        )
    };
    match object.kind {
        ObjectKind::Mesh => {
            let mesh = doc
                .mesh(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
            let view = if document.character_axis_active() {
                ensure!(!document.linked_preview(), "Switch to Edit Shape");
                document.parameter_timeline()
            } else {
                None
            };
            let deform = view.as_ref().is_some_and(|v| {
                v.rows.iter().enumerate().any(|(i, r)| {
                    v.row_selected(i)
                        && r.target == *object
                        && r.kind == crate::ParameterGridKind::Deform
                })
            });
            // At the neutral sample of this mesh's BlendShape, edit the
            // existing ordinary keyform. The blend axis cannot create one.
            let at_blend_base = |view: &crate::ParameterTimeline| {
                doc.blend_bindings_for_target(&object.id)
                    .filter(|b| doc.blend_binding_active(b))
                    .filter_map(|b| doc.blend_key_table(&b.key_table_id))
                    .any(|table| {
                        table.parameter_id == view.context.axis.id
                            && scene.parameter_values().get(&table.parameter_id)
                                == Some(&table.keys[table.base_key_idx])
                    })
            };
            let source = if !deform
                && let Some((binding, index, weight)) =
                    blend_edit_target(document, doc, scene.parameter_values(), object)?
            {
                MeshSource::BlendShape(binding, index, weight)
            } else if let Some(view) = view.filter(|v| deform || !at_blend_base(v)) {
                let sample = document.canvas_sample(&view, object)?;
                if sample.missing() {
                    MeshSource::Sample(sample)
                } else {
                    sampled_mesh(doc, object, &sample)?
                }
            } else if let Some(binding) =
                doc.binding_for_mesh(&object.id).filter(|b| active(&b.axes))
            {
                let index = slot(&binding.axes)?;
                MeshSource::Keyform(binding, index)
            } else {
                MeshSource::Base
            };
            check_destination(matches!(source, MeshSource::Base))?;
            Ok(ResolvedControl::Mesh(mesh, source))
        }
        ObjectKind::Deformer => {
            let transform = doc
                .transform(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Deformer no longer exists"))?;
            if let Some(hint) = deformer_blend_edit_hint(doc, scene, object) {
                bail!(hint);
            }
            if document.character_axis_active() {
                let view = document
                    .parameter_timeline()
                    .ok_or_else(|| anyhow::anyhow!("Open a character axis"))?;
                let sample = document.canvas_sample(&view, object)?;
                if sample.missing() {
                    return Ok(ResolvedControl::PendingDeformer(transform, sample));
                }
                return sampled_deformer(doc, transform, object, &sample);
            }
            let binding = doc
                .binding_for_scene(&object.id)
                .filter(|b| active(&b.axes))
                .map(|binding| slot(&binding.axes).map(|slot| (binding, slot)))
                .transpose()?;
            check_destination(binding.is_none())?;
            Ok(ResolvedControl::Deformer(transform, binding))
        }
        _ => bail!("This canvas object has no editable control points"),
    }
}

#[derive(Clone)]
pub(crate) struct WarpEdit {
    skin: Option<Vec<(Vec2, Option<zipzi_core::skeleton::BoneWorld>)>>,
    transform: Transform,
    binding: Option<SceneBinding>,
    controller: zipzi_core::WarpBezier,
    stored_controller: Option<zipzi_core::WarpBezier>,
}

/// Prefer the focused parameter or opened binding. Without either, one
/// contributing BlendShape on an exact stored key is unambiguous. Mixed or
/// multiple contributions still require an explicit authoring destination.
pub(crate) fn blend_edit_target<'a>(
    document: &Document,
    doc: &'a zipzi_core::state::DocumentState,
    values: &zipzi_core::PreviewValues,
    object: &ObjectRef,
) -> Result<Option<(&'a zipzi_core::BlendShapeBinding, usize, f32)>> {
    #[cfg(feature = "bench-instrumentation")]
    let _span = zipzi_core::benchmark::span("overlay.mesh_blend_target");
    Ok(zipzi_core::evaluation::resolve_blend_edit_target(
        doc,
        &object.id,
        values,
        document
            .context()
            .active_binding
            .as_ref()
            .map(|b| b.id.as_str()),
        document
            .context()
            .parameter_focus
            .as_ref()
            .map(|p| p.id.as_str()),
    )?)
}

/// Base deformer poses remain editable when their BlendShapes are neutral.
/// Nonzero deltas need their own authoring path rather than an implicit base edit.
fn deformer_blend_edit_hint(
    doc: &zipzi_core::state::DocumentState,
    scene: &CanvasScene,
    object: &ObjectRef,
) -> Option<String> {
    let values = scene.parameter_values();
    let parameters: Vec<_> = doc
        .blend_bindings_for_target(&object.id)
        .filter(|b| !zipzi_core::evaluation::evaluate_blend_binding(doc, values, b).is_empty())
        .map(|b| {
            let table = doc.blend_key_table(&b.key_table_id).unwrap();
            let p = doc.parameter(&table.parameter_id).unwrap();
            let name = if p.name.trim().is_empty() {
                &p.runtime_id
            } else {
                &p.name
            };
            format!("\"{name}\" ({})", values[&p.id])
        })
        .collect();
    (!parameters.is_empty()).then(|| {
        format!(
            "Set {} to their BlendShape base keyforms before editing this deformer",
            parameters.join(", ")
        )
    })
}

pub(crate) enum ControlDescription {
    Writable(WritableControl),
    ReadOnly(String),
}

pub(crate) struct WritableControl {
    pub label: String,
    pub mesh_weight: Option<f32>,
    pub blend_shape: bool,
}

impl ControlEdit {
    /// Read-only capability query for the overlay. Never clones authoring
    /// meshes or entire keyform tables on pointer/hover redraws.
    pub fn describe(
        document: &Document,
        scene: &CanvasScene,
        object: &ObjectRef,
    ) -> Result<ControlDescription> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("overlay.describe");
        document.ensure_editable(std::slice::from_ref(object))?;
        let doc = document.model();
        let target = match resolve_target(document, &doc, scene, object) {
            Ok(target) => target,
            Err(error) => return Ok(ControlDescription::ReadOnly(error.to_string())),
        };
        let keyform_label = |axes: &[zipzi_core::BindingAxis]| {
            let keys = axes
                .iter()
                .filter(|a| !a.parameter_id.is_empty())
                .map(|axis| {
                    let value = scene
                        .parameter_values()
                        .get(&axis.parameter_id)
                        .copied()
                        .unwrap_or(0.);
                    let name = doc
                        .parameter(&axis.parameter_id)
                        .map_or(axis.parameter_id.as_str(), |p| p.name.as_str());
                    format!("{name} = {value}")
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("Keyform · {keys}")
        };
        let (label, mesh_weight, blend_shape) = match target {
            ResolvedControl::Mesh(mesh, source) => {
                if mesh.parent_id.is_some()
                    && !scene.skeleton.worlds.contains_key(mesh.parent())
                    && !scene.control(mesh.parent()).is_some_and(|c| c.enabled)
                {
                    return Ok(ControlDescription::ReadOnly(
                        "Parent space is unavailable".into(),
                    ));
                }
                match source {
                    MeshSource::Sample(_) => ("Keyform · current value".into(), Some(1.), false),
                    MeshSource::Deform(_) => ("Deform".into(), Some(1.), false),
                    MeshSource::Base => ("Base shape".into(), Some(1.), false),
                    MeshSource::Keyform(binding, _) => {
                        (keyform_label(&binding.axes), Some(1.), false)
                    }
                    MeshSource::BlendShape(binding, slot, weight) => {
                        let table = doc.blend_key_table(&binding.key_table_id).unwrap();
                        let p = doc.parameter(&table.parameter_id).unwrap();
                        (
                            format!("BlendShape delta · {} = {}", p.name, table.keys[slot]),
                            Some(weight),
                            true,
                        )
                    }
                }
            }
            ResolvedControl::PendingDeformer(..) => ("Keyform · current value".into(), None, false),
            ResolvedControl::Deformer(_, binding) => (
                binding.map_or_else(
                    || "Base shape".into(),
                    |(binding, _)| keyform_label(&binding.axes),
                ),
                None,
                false,
            ),
        };
        Ok(ControlDescription::Writable(WritableControl {
            label,
            mesh_weight,
            blend_shape,
        }))
    }

    /// Pointer gestures and keyboard edits share target validation and point mode.
    pub fn prepare_targets(
        document: &Document,
        scene: &CanvasScene,
        targets: &[ObjectRef],
        original_points: bool,
    ) -> Result<(Vec<Self>, Option<HostedDraft>)> {
        ensure!(
            !targets.iter().any(|r| scene
                .ancestors(r)
                .iter()
                .any(|parent| targets.contains(parent))),
            "Select controls from one deformation level at a time"
        );
        ensure!(
            !targets.iter().any(|r| r.kind == ObjectKind::Deformer)
                || !targets.iter().any(|r| r.kind == ObjectKind::Mesh
                    && !document.model().glues_for_mesh(&r.id).is_empty()),
            "Edit Glue-connected meshes separately from deformer controls"
        );
        document.ensure_editable(targets)?;
        let doc = document.model();
        let resolved = targets
            .iter()
            .map(|object| resolve_target(document, &doc, scene, object))
            .collect::<Result<Vec<_>>>()?;

        // Stage every missing coordinate together, then capture the sampled
        // positions as the gesture baseline. A no-op drops the whole draft.
        let mut samples = resolved
            .iter()
            .filter_map(|target| match target {
                ResolvedControl::Mesh(_, MeshSource::Sample(sample))
                | ResolvedControl::PendingDeformer(_, sample) => Some(sample),
                _ => None,
            })
            .peekable();
        let draft = if samples.peek().is_some() {
            ensure!(
                !document.has_pending_edit(),
                "Finish the current edit first"
            );
            let mut draft = document
                .session
                .begin_draft("Edit canvas controls", None)?
                .interactive()?;
            draft.apply(|commands| samples.try_for_each(|sample| sample.apply(commands)))?;
            Some(draft)
        } else {
            None
        };
        let staged = draft.as_ref().map(HostedDraft::candidate_document);
        let mut edits = Vec::with_capacity(targets.len());
        for (object, source) in targets.iter().zip(resolved) {
            let source = match source {
                ResolvedControl::Mesh(mesh, MeshSource::Sample(sample)) => {
                    let model = staged.as_deref().expect("staged missing coordinates");
                    ResolvedControl::Mesh(mesh, sampled_mesh(model, object, &sample)?)
                }
                ResolvedControl::PendingDeformer(transform, sample) => sampled_deformer(
                    staged.as_deref().expect("staged missing coordinates"),
                    transform,
                    object,
                    &sample,
                )?,
                source => source,
            };
            let mut edit = Self::from_resolved(document, scene, object, source)?;
            edit.set_original_points(original_points);
            edits.push(edit);
        }
        Ok((edits, draft))
    }

    #[cfg(test)]
    pub fn prepare(document: &Document, scene: &CanvasScene, object: &ObjectRef) -> Result<Self> {
        document.ensure_editable(std::slice::from_ref(object))?;
        let doc = document.model();
        Self::from_resolved(
            document,
            scene,
            object,
            resolve_target(document, &doc, scene, object)?,
        )
    }

    fn from_resolved(
        document: &Document,
        scene: &CanvasScene,
        object: &ObjectRef,
        resolved: ResolvedControl<'_>,
    ) -> Result<Self> {
        let doc = document.model();
        let (original, ids, positions, slot, parent_id, rotation) = match &resolved {
            ResolvedControl::PendingDeformer(..) => bail!("Stage the deformer sample first"),
            ResolvedControl::Mesh(mesh, source) => {
                let (original, positions, slot) = match source {
                    MeshSource::Sample(_) => bail!("Key this shape first"),
                    MeshSource::Deform(original) => {
                        let EditOriginal::Deform { offsets, .. } = original else {
                            unreachable!()
                        };
                        let by_id = offsets
                            .iter()
                            .map(|o| (o.vertex_id, o.offset))
                            .collect::<std::collections::HashMap<_, _>>();
                        (
                            original.clone(),
                            mesh.vertex_ids
                                .iter()
                                .map(|id| by_id.get(id).copied().unwrap_or_default())
                                .collect(),
                            None,
                        )
                    }
                    MeshSource::Base => (
                        EditOriginal::Mesh((*mesh).clone()),
                        mesh.base_positions.clone(),
                        None,
                    ),
                    MeshSource::Keyform(binding, slot) => (
                        EditOriginal::MeshBinding((*binding).clone()),
                        binding
                            .columns
                            .positions(*slot)
                            .ok_or_else(|| anyhow::anyhow!("Positions are driven independently"))?
                            .to_vec(),
                        Some(*slot),
                    ),
                    MeshSource::BlendShape(binding, slot, _) => {
                        let zipzi_core::DeltaKeyforms::Mesh(forms) = &binding.keyforms else {
                            bail!("BlendShape destination does not contain mesh keyforms");
                        };
                        (
                            EditOriginal::BlendBinding((*binding).clone()),
                            forms[*slot].positions.clone(),
                            Some(*slot),
                        )
                    }
                };
                (
                    original,
                    mesh.vertex_ids.clone(),
                    positions,
                    slot,
                    mesh.parent(),
                    false,
                )
            }
            ResolvedControl::Deformer(transform, binding) => {
                let rotation = transform.rotation().is_some();
                let (original, positions, slot) = if let Some((binding, slot)) = binding {
                    let sample = binding.track.sample(*slot);
                    let positions = if rotation {
                        vec![Vec2::new(
                            sample.rotation.origin.x as f32,
                            sample.rotation.origin.y as f32,
                        )]
                    } else {
                        sample.positions.to_vec()
                    };
                    (
                        EditOriginal::SceneBinding((*binding).clone()),
                        positions,
                        Some(*slot),
                    )
                } else {
                    let points = match &transform.data {
                        zipzi_core::TransformData::Warp(warp) => warp.points.clone(),
                        zipzi_core::TransformData::Rotation(rotation) => {
                            let p = rotation.pose.origin;
                            vec![Vec2::new(p.x as f32, p.y as f32)]
                        }
                    };
                    (EditOriginal::Transform((*transform).clone()), points, None)
                };
                let ids = (0..positions.len() as u32).collect();
                (original, ids, positions, slot, transform.parent(), rotation)
            }
        };
        let warp = if object.kind == ObjectKind::Deformer && !rotation {
            let transform = doc.transform(&object.id).unwrap().clone();
            // Keep undriven bindings in the write set; only the selected form
            // determines whether this gesture edits a keyform or the base Warp.
            let binding = match &original {
                EditOriginal::SceneBinding(binding) => Some(binding.clone()),
                _ => doc.binding_for_scene(&object.id).cloned(),
            };
            let warp = transform.warp().unwrap();
            let stored = binding
                .as_ref()
                .zip(slot)
                .map_or(&warp.bezier, |(b, slot)| {
                    let SceneTrack::Warp { keyforms, .. } = &b.track else {
                        unreachable!("a Warp edit has Warp keyforms")
                    };
                    &keyforms[slot].bezier
                });
            let controller = stored.clone().unwrap_or_else(|| {
                transform
                    .warp_authoring
                    .as_ref()
                    .and_then(|s| s.bezier_grid)
                    .map_or_else(
                        || {
                            zipzi_core::WarpBezier::from_lattice(
                                warp.rows,
                                warp.columns,
                                warp.quad,
                                &positions,
                            )
                        },
                        |grid| {
                            zipzi_core::WarpBezier::from_lattice_grid(
                                warp.rows,
                                warp.columns,
                                warp.quad,
                                &positions,
                                grid,
                            )
                        },
                    )
            });
            let stored_controller = stored.clone();
            let skin = if let Some(skin) = &transform.warp_skinning {
                let pose = zipzi_core::evaluation::warp_binding_pose(
                    &*doc,
                    &object.id,
                    scene.parameter_values(),
                )?;
                let rig = doc
                    .prepared_rig()
                    .map_err(Clone::clone)?
                    .ok_or_else(|| anyhow::anyhow!("Missing Warp rig"))?;
                Some(
                    skin.binding
                        .vertices
                        .iter()
                        .zip(pose.skinned)
                        .map(|(v, p)| {
                            let basis = zipzi_core::evaluation::pose_edit::skin_edit_basis(
                                v,
                                skin.binding.reference,
                                |key| {
                                    let i = *rig.bone_tree().indices().get(key)?;
                                    Some((rig.skin_bind()[i], pose.worlds[i]))
                                },
                            );
                            (p, basis)
                        })
                        .collect(),
                )
            } else {
                None
            };
            Some(WarpEdit {
                skin,
                transform,
                binding,
                controller,
                stored_controller,
            })
        } else {
            None
        };
        let original = if let Some(w) = &warp {
            let mut all = vec![EditOriginal::Transform(w.transform.clone())];
            if let Some(b) = &w.binding {
                all.push(EditOriginal::SceneBinding(b.clone()));
            }
            EditOriginal::Batch(all)
        } else {
            original
        };
        let target = if let ResolvedControl::Mesh(native, source) = &resolved {
            let local = crate::mesh_edit::parent_input(&doc, native, scene, None)?;
            let geometry = scene
                .mesh(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Mesh preview is unavailable"))?;
            let edit = crate::mesh_edit::MeshEdit {
                local,
                displayed: geometry.vertices.iter().map(|(_, p)| *p).collect(),
                weight: match source {
                    MeshSource::BlendShape(_, _, weight) => *weight,
                    _ => 1.,
                },
                glue: scene.glue_map.clone(),
                original_points: false,
                skin_bases: crate::mesh_edit::skin_bases(&doc, native, scene)?,
                has_base_dependencies: matches!(&original, EditOriginal::Mesh(_))
                    && (native.skinning.is_some() || native.has_frame_positions()),
            };
            ControlTarget::Mesh { edit, slot }
        } else if let Some(warp) = warp {
            ControlTarget::Warp {
                edit: Box::new(warp),
                slot,
            }
        } else {
            ControlTarget::Rotation { slot }
        };
        Ok(Self {
            object: object.clone(),
            point_weights: Default::default(),
            original,
            ids,
            positions,
            space: ControlSpace::new(document, scene, parent_id)?,
            target,
            kept_children: None,
        })
    }
    pub(crate) fn mesh(&self) -> Option<&crate::mesh_edit::MeshEdit> {
        match &self.target {
            ControlTarget::Mesh { edit, .. } => Some(edit),
            _ => None,
        }
    }

    pub(crate) fn set_original_points(&mut self, original_points: bool) {
        if let ControlTarget::Mesh { edit, .. } = &mut self.target {
            edit.original_points = original_points;
        }
    }

    pub(crate) fn is_deformer(&self) -> bool {
        !matches!(self.target, ControlTarget::Mesh { .. })
    }

    pub(crate) fn is_rotation(&self) -> bool {
        matches!(self.target, ControlTarget::Rotation { .. })
    }

    fn warp(&self) -> Option<&WarpEdit> {
        match &self.target {
            ControlTarget::Warp { edit, .. } => Some(edit),
            _ => None,
        }
    }

    pub(crate) fn warp_shape_target(&self) -> Result<zipzi_core::document::ShapeTarget> {
        use zipzi_core::document::ShapeTarget;
        let warp = self
            .warp()
            .ok_or_else(|| anyhow::anyhow!("Select a Warp"))?;
        let Some(slot) = self.slot() else {
            return Ok(ShapeTarget::Base);
        };
        let binding = warp
            .binding
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Missing Warp binding"))?;
        let SceneTrack::Warp { keyforms, .. } = &binding.track else {
            bail!("Missing Warp track");
        };
        Ok(ShapeTarget::Ordinary {
            binding_id: binding.id.clone(),
            samples: keyforms[slot].samples.clone(),
        })
    }

    pub(crate) fn slot(&self) -> Option<usize> {
        match self.target {
            ControlTarget::Mesh { slot, .. }
            | ControlTarget::Warp { slot, .. }
            | ControlTarget::Rotation { slot } => slot,
        }
    }

    fn keep_children_edit(
        &self,
        data: &zipzi_core::TransformData,
    ) -> zipzi_core::document::SceneContentEdit {
        use zipzi_core::{TransformData, document::SceneContentEdit as E};
        match data {
            TransformData::Warp(warp) => E::WarpKeepChildren {
                transform_id: self.object.id.clone(),
                warp: warp.clone(),
            },
            TransformData::Rotation(rotation) => E::RotationKeepChildren {
                transform_id: self.object.id.clone(),
                rotation: rotation.clone(),
            },
        }
    }
    pub(crate) fn keep_deformer_children(&mut self, document: &Document) -> Result<()> {
        let model = document.model();
        let transform = model
            .transform(&self.object.id)
            .ok_or_else(|| anyhow::anyhow!("Keep children requires deformer controls"))?;
        let plan = model
            .builder()
            .edit_scene_content(
                self.keep_children_edit(&transform.data),
                Default::default(),
                &Default::default(),
            )
            .map_err(crate::AuthoringPlanningError::from_status)?;
        let mut originals = Vec::new();
        for id in &plan.affected {
            if let Some(v) = model.transform(id) {
                originals.push(EditOriginal::Transform(v.clone()));
            } else if let Some(v) = model.mesh(id) {
                originals.push(EditOriginal::Mesh(v.clone()));
            } else if let Some(v) = model.binding(id) {
                originals.push(EditOriginal::MeshBinding(v.clone()));
            } else if let Some(v) = model.scene_binding(id) {
                originals.push(EditOriginal::SceneBinding(v.clone()));
            } else if let Some(v) = model.blend_binding(id) {
                originals.push(EditOriginal::BlendBinding(v.clone()));
            }
        }
        self.kept_children = Some(EditOriginal::Batch(originals));
        Ok(())
    }
    fn write_kept_children(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        data: &zipzi_core::TransformData,
    ) -> Result<()> {
        // Restore press channels before each preview; Warp and Rotation share
        // this publication path instead of accumulating inverse conversions.
        self.kept_children.as_ref().unwrap().restore(edit)?;
        edit.edit_scene_content(
            self.keep_children_edit(data),
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    }
    pub fn to_model(&self, p: Vec2) -> ModelPoint {
        self.space.to_model(p)
    }
    fn from_model(&self, p: ModelPoint, initial: Vec2) -> Result<Vec2> {
        self.space.from_model(p, initial)
    }
    pub(crate) fn mesh_positions(
        &self,
        displacement: &[(usize, crate::ModelVector)],
    ) -> Result<Vec<Vec2>> {
        let mesh = self
            .mesh()
            .ok_or_else(|| anyhow::anyhow!("Not a mesh target"))?;
        let mut positions = self.positions.clone();
        for &(slot, delta) in displacement {
            if delta.x == 0. && delta.y == 0. {
                continue;
            }
            if let Some(bases) = &mesh.skin_bases {
                let delta = if self.space.parent.is_some() {
                    let initial = mesh.local[slot];
                    let before = self.to_model(initial);
                    let p = self.from_model(
                        ModelPoint {
                            x: before.x + delta.x,
                            y: before.y + delta.y,
                        },
                        initial,
                    )?;
                    crate::ModelVector {
                        x: p.x - initial.x,
                        y: p.y - initial.y,
                    }
                } else {
                    delta
                };
                let [x, y] = bases[slot]
                    .and_then(|basis| {
                        basis.authoring_point([f64::from(delta.x), f64::from(delta.y)])
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!("Vertex {} has a singular skinning basis", self.ids[slot])
                    })?;
                positions[slot].x += (x / f64::from(mesh.weight)) as f32;
                positions[slot].y += (y / f64::from(mesh.weight)) as f32;
                continue;
            }
            let initial = mesh.local[slot];
            let before = self.to_model(initial);
            let local = self.from_model(
                ModelPoint {
                    x: before.x + delta.x,
                    y: before.y + delta.y,
                },
                initial,
            )?;
            positions[slot].x += (local.x - initial.x) / mesh.weight;
            positions[slot].y += (local.y - initial.y) / mesh.weight;
        }
        ensure!(
            positions.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
            "Cannot map this drag to finite source positions"
        );
        Ok(positions)
    }
    pub(crate) fn write_mesh(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        positions: Vec<Vec2>,
    ) -> Result<()> {
        match &self.original {
            EditOriginal::Deform {
                application,
                samples,
                ..
            } => {
                let offsets = self
                    .ids
                    .iter()
                    .copied()
                    .zip(positions)
                    .filter(|(_, p)| p.x != 0. || p.y != 0.)
                    .map(
                        |(vertex_id, offset)| zipzi_core::skeleton::MeshVertexOffset {
                            vertex_id,
                            offset,
                        },
                    )
                    .collect();
                edit.edit_function(zipzi_core::function::FunctionEdit::SetDeformCell {
                    id: application.clone(),
                    samples: samples.clone(),
                    offsets,
                })?;
            }
            EditOriginal::Mesh(m) => {
                edit.set_vertex_positions(
                    &m.id,
                    &self
                        .ids
                        .iter()
                        .copied()
                        .zip(positions.iter().copied())
                        .collect::<Vec<_>>(),
                )?;
            }
            EditOriginal::MeshBinding(b) => {
                let samples = zipzi_core::function::GridLayout::new(&b.axes)
                    .sample_ids(self.slot().expect("resolved keyform"))
                    .unwrap();
                edit.set_mesh_cell(
                    &b.id,
                    zipzi_sdk::MeshCellEdit {
                        samples,
                        value: zipzi_core::MeshCellValue::Positions { positions },
                    },
                )?;
            }
            EditOriginal::BlendBinding(b) => {
                let mut b = b.clone();
                let zipzi_core::DeltaKeyforms::Mesh(forms) = &mut b.keyforms else {
                    unreachable!()
                };
                forms[self.slot().expect("resolved keyform")].positions = positions;
                edit.replace_blend_binding(b)?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }
    pub fn preview(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        selected: &[u32],
        change: ControlChange,
    ) -> Result<()> {
        let selected: std::collections::HashSet<u32> = selected.iter().copied().collect();
        let change = match &self.target {
            ControlTarget::Rotation { .. } => self.rotation_frame_change(change)?,
            ControlTarget::Warp { edit: warp, .. } => {
                return self.preview_warp(edit, &selected, change, warp);
            }
            ControlTarget::Mesh { .. } => {
                bail!("Mesh previews require the shared mesh displacement pass")
            }
        };
        let mut positions = self.positions.clone();
        for (id, p) in self.ids.iter().zip(&mut positions) {
            if selected.contains(id) || change.moves_all() {
                let before = self.to_model(*p);
                let desired = change.apply_to(before);
                // Preserve f64 origins and no-op history when no translation is requested.
                if desired != before {
                    *p = self.from_model(desired, *p)?;
                }
            }
        }
        let update_rotation = |pose: &mut zipzi_core::RotationPose| {
            pose.origin.x += (positions[0].x - self.positions[0].x) as f64;
            pose.origin.y += (positions[0].y - self.positions[0].y) as f64;
            if let ControlChange::Rotation { angle, scale, .. } = change {
                pose.angle += angle;
                pose.scale *= scale;
            }
        };
        if let ControlChange::Rotation { angle, scale, .. } = change {
            ensure!(
                angle.is_finite() && scale.is_finite() && scale > 0.,
                "Invalid rotation or scale"
            );
            let pose = match &self.original {
                EditOriginal::Transform(t) => t.rotation().unwrap().pose,
                EditOriginal::SceneBinding(b) => {
                    b.track
                        .sample(self.slot().expect("resolved keyform"))
                        .rotation
                }
                _ => bail!("Not a rotation deformer"),
            };
            let (minimum, maximum) = edit
                .read_document()?
                .transform(&self.object.id)
                .ok_or_else(|| anyhow::anyhow!("Deformer no longer exists"))?
                .rotation_scale_bounds();
            ensure!(
                (minimum..=maximum).contains(&(pose.scale * scale).abs()),
                "Rotation scale magnitude must be between {minimum} and {maximum}"
            );
            ensure!(
                (-3600. ..=3600.).contains(&(pose.angle + angle)),
                "Rotation angle must be between -3600 and 3600 degrees"
            );
        }
        match &self.original {
            EditOriginal::Transform(base) => {
                let mut rotation = base.rotation().expect("rotation baseline").clone();
                update_rotation(&mut rotation.pose);
                if self.kept_children.is_some() {
                    self.write_kept_children(edit, &zipzi_core::TransformData::Rotation(rotation))?;
                } else {
                    let mut transform = base.clone();
                    transform.data = zipzi_core::TransformData::Rotation(rotation);
                    edit.replace_transform(transform)?;
                }
            }
            EditOriginal::SceneBinding(binding) => {
                let SceneTrack::Rotation { keyforms, .. } = &binding.track else {
                    bail!("Not a rotation keyform");
                };
                let mut form = keyforms[self.slot().expect("resolved rotation keyform")].clone();
                update_rotation(&mut form.rotation);
                edit.set_scene_keyform(&binding.id, zipzi_core::SceneKeyform::Rotation(form))?;
            }
            _ => bail!("Not a rotation baseline"),
        }
        Ok(())
    }
    fn rotation_frame_change(&self, change: ControlChange) -> Result<ControlChange> {
        let ControlChange::Transform { scale, radians, .. } = change else {
            return Ok(change);
        };
        let origin = self.positions[0];
        let world_origin = self.to_model(origin);
        let desired_origin = change.apply_to(world_origin);
        let translation = crate::ModelVector {
            x: desired_origin.x - world_origin.x,
            y: desired_origin.y - world_origin.y,
        };
        if scale == [1., 1.] && radians == 0. {
            return Ok(ControlChange::MoveAll(translation));
        }
        if let (Some(parent), Some((rows, columns, _))) =
            (&self.space.parent, self.space.parent_shape)
        {
            let p = &parent.points;
            let a = p[0];
            let b = p[columns];
            let c = p[rows * (columns + 1)];
            ensure!(
                p.iter().enumerate().all(|(i, q)| {
                    let u = (i % (columns + 1)) as f32 / columns as f32;
                    let v = (i / (columns + 1)) as f32 / rows as f32;
                    (q.x - a.x - (b.x - a.x) * u - (c.x - a.x) * v)
                        .hypot(q.y - a.y - (b.y - a.y) * u - (c.y - a.y) * v)
                        < 0.001
                }),
                "Rotation frame transforms require an affine parent space"
            );
        }
        let center = self.from_model(desired_origin, origin)?;
        let mut axes = [
            Vec2::new(origin.x + 1., origin.y),
            Vec2::new(origin.x, origin.y + 1.),
        ];
        for p in &mut axes {
            let world = change.apply_to(self.to_model(*p));
            let local = self.from_model(world, *p)?;
            *p = Vec2::new(local.x - center.x, local.y - center.y);
        }
        let [a, b] = axes;
        let sx = a.x.hypot(a.y);
        let sy = b.x.hypot(b.y);
        ensure!(
            sx > 1e-6
                && sy > 1e-6
                && (sx - sy).abs() < 0.001 * sx.max(sy)
                && (a.x * b.x + a.y * b.y).abs() < 0.001 * sx * sy
                && a.x * b.y - a.y * b.x > 0.,
            "This parent space cannot represent the requested Rotation transform"
        );
        Ok(ControlChange::Rotation {
            translation,
            angle: a.y.atan2(a.x).to_degrees(),
            scale: sx,
        })
    }
}

impl ControlEdit {
    /// A lattice brush leaves the Bezier controller and all authoring metadata intact.
    pub(crate) fn preview_lattice_displacements(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        displacement: &std::collections::HashMap<crate::ComponentRef, crate::ModelVector>,
    ) -> Result<()> {
        let original = self
            .warp()
            .ok_or_else(|| anyhow::anyhow!("Not a Warp lattice"))?;
        let mut positions = self.positions.clone();
        for (id, point) in self.ids.iter().zip(&mut positions) {
            let Some(delta) = displacement.get(&crate::ComponentRef {
                object: self.object.clone(),
                id: *id,
            }) else {
                continue;
            };
            if delta.x == 0. && delta.y == 0. {
                continue;
            }
            let initial = self.lattice_input(*id, *point);
            let before = self.to_model(initial);
            let target = self.from_model(
                ModelPoint {
                    x: before.x + delta.x,
                    y: before.y + delta.y,
                },
                initial,
            )?;
            *point = self.lattice_delta(*id, *point, initial, target)?;
        }
        self.write_warp(
            edit,
            original,
            positions,
            original.stored_controller.clone(),
        )
    }

    fn changed_point(&self, p: Vec2, change: ControlChange) -> Result<Vec2> {
        let before = self.to_model(p);
        let desired = change.apply_to(before);
        if desired == before {
            Ok(p)
        } else {
            self.from_model(desired, p)
        }
    }
    fn lattice_input(&self, id: u32, point: Vec2) -> Vec2 {
        self.warp()
            .and_then(|w| w.skin.as_ref())
            .map_or(point, |skin| skin[id as usize].0)
    }
    fn lattice_delta(&self, id: u32, point: Vec2, initial: Vec2, target: Vec2) -> Result<Vec2> {
        let Some(skin) = self.warp().and_then(|w| w.skin.as_ref()) else {
            return Ok(target);
        };
        let [x, y] = skin[id as usize]
            .1
            .and_then(|b| {
                b.authoring_point([(target.x - initial.x) as f64, (target.y - initial.y) as f64])
            })
            .ok_or_else(|| anyhow::anyhow!("Singular skinning basis at Warp point {id}"))?;
        Ok(Vec2::new(point.x + x as f32, point.y + y as f32))
    }
    fn changed_weighted_point(&self, id: u32, p: Vec2, change: ControlChange) -> Result<Vec2> {
        let initial = self.lattice_input(id, p);
        let before = self.to_model(initial);
        let after = change.apply_to(before);
        let weight = *self.point_weights.get(&id).unwrap_or(&1.);
        let desired = ModelPoint {
            x: before.x + (after.x - before.x) * weight,
            y: before.y + (after.y - before.y) * weight,
        };
        if desired == before {
            Ok(p)
        } else {
            self.lattice_delta(id, p, initial, self.from_model(desired, initial)?)
        }
    }
    fn preview_warp(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        selected: &std::collections::HashSet<u32>,
        change: ControlChange,
        original: &WarpEdit,
    ) -> Result<()> {
        let mut controller = original.controller.clone();
        let all = change.moves_all();
        let bezier = selected
            .iter()
            .any(|id| crate::warp_bezier::component(*id).is_some());
        let lattice = selected
            .iter()
            .any(|id| crate::warp_bezier::component(*id).is_none());
        let old = original.transform.warp().unwrap();
        for (i, n) in controller.nodes.iter_mut().enumerate() {
            let anchor = all || selected.contains(&crate::warp_bezier::component_id(i, 0));
            if anchor {
                n.position = self.changed_point(n.position, change)?;
            }
            for h in 0..4 {
                if anchor || selected.contains(&crate::warp_bezier::component_id(i, h + 1)) {
                    n.handles[h] = self.changed_point(n.handles[h], change)?;
                }
            }
        }
        let settings = original
            .transform
            .warp_authoring
            .clone()
            .unwrap_or_default();
        if bezier && !all {
            let patches = selected
                .iter()
                .filter_map(|id| crate::warp_bezier::component(*id))
                .map(|(node, part)| zipzi_core::WarpBezierControlPatch {
                    node: node as u32,
                    component: part as u8,
                    point: if part == 0 {
                        controller.nodes[node].position
                    } else {
                        controller.nodes[node].handles[part - 1]
                    },
                })
                .collect::<Vec<_>>();
            let mut influenced = original
                .controller
                .edit_controls(&patches, settings.edit_mode)
                .map_err(|s| anyhow::anyhow!(s.message))?;
            for (i, node) in controller.nodes.iter().enumerate() {
                if selected.contains(&crate::warp_bezier::component_id(i, 0)) {
                    influenced.nodes[i] = node.clone();
                }
            }
            controller = influenced;
        }
        let controller_changed = controller != original.controller;
        // Controller edits never change the user's explicit runtime lattice density.
        let rows = old.rows;
        let columns = old.columns;
        let baseline = self.positions.clone();
        let mut positions = if all {
            baseline
                .into_iter()
                .enumerate()
                .map(|(i, p)| self.changed_weighted_point(i as u32, p, change))
                .collect::<Result<Vec<_>>>()?
        } else if bezier && controller_changed {
            if settings.auto_reform {
                controller.lattice(rows, columns)
            } else {
                controller.apply_delta(&original.controller, rows, columns, &baseline)
            }
        } else {
            baseline
                .into_iter()
                .enumerate()
                .map(|(i, p)| {
                    if selected.contains(&(i as u32)) {
                        self.changed_weighted_point(i as u32, p, change)
                    } else {
                        Ok(p)
                    }
                })
                .collect::<Result<Vec<_>>>()?
        };
        if bezier && lattice && !all {
            // A selected lattice point follows its own press position exactly
            // once, even when a selected Bezier anchor also influences it.
            for (i, p) in positions.iter_mut().enumerate() {
                if selected.contains(&(i as u32)) {
                    *p = self.changed_weighted_point(i as u32, self.positions[i], change)?;
                }
            }
        }
        // A return to the press shape restores absent metadata as well. In a
        // mixed selection the controller can stay still while grid points move.
        if positions == self.positions && !controller_changed {
            return self.write_warp(
                edit,
                original,
                self.positions.clone(),
                original.stored_controller.clone(),
            );
        }
        let stored = if bezier || all {
            Some(controller)
        } else {
            original.stored_controller.clone()
        };
        self.write_warp(edit, original, positions, stored)
    }
    fn write_warp(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        original: &WarpEdit,
        positions: Vec<Vec2>,
        controller: Option<zipzi_core::WarpBezier>,
    ) -> Result<()> {
        if self.kept_children.is_none()
            && let Some((binding, slot)) = original.binding.as_ref().zip(self.slot())
        {
            let SceneTrack::Warp { keyforms, .. } = &binding.track else {
                unreachable!("a Warp edit has Warp keyforms")
            };
            let mut form = keyforms[slot].clone();
            form.positions = positions;
            form.bezier = controller;
            edit.set_scene_keyform(&binding.id, zipzi_core::SceneKeyform::Warp(form))?;
            return Ok(());
        }
        let mut transform = original.transform.clone();
        if self.slot().is_none() {
            let warp = transform.warp_mut().unwrap();
            warp.points = positions;
            warp.bezier = controller;
        }
        if self.kept_children.is_some() {
            self.write_kept_children(edit, &transform.data)?;
        } else {
            edit.replace_transform(transform)?;
            if let Some(binding) = &original.binding {
                edit.replace_scene_binding(binding.clone())?;
            }
        }
        Ok(())
    }
}
