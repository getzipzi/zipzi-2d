//! Fixed authoring target for one pointer gesture. Selection and evaluated pixels
//! never become implicit write destinations during a drag.
use crate::{
    CanvasScene, ControlGeometry, ControlKind, Document, ModelPoint, ObjectKind, ObjectRef,
};
use anyhow::{Result, bail, ensure};
use zipzi_core::SceneTrackEvaluation;
use zipzi_core::WarpBezierEvaluation;
use zipzi_core::{Mesh, MeshBinding, SceneBinding, SceneTrack, Transform, Vec2};

fn keyform_edit_hint(
    doc: &zipzi_core::state::DocumentState,
    parameters: &[zipzi_core::EvaluatedParameter],
    axes: &[zipzi_core::BindingAxis],
) -> String {
    let active: Vec<_> = axes.iter().filter(|a| !a.parameter_id.is_empty()).collect();
    let value = |id: &str| parameters.iter().find(|p| p.id == id).map(|p| p.value);
    let off_keys: Vec<_> = active
        .iter()
        .copied()
        .filter(|axis| {
            !value(&axis.parameter_id)
                .is_some_and(|v| axis.keys.iter().any(|k| (v - k).abs() < 1e-6))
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
            match value(id) {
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
    use zipzi_core::{BindingAxis, Canvas, EvaluatedParameter, Parameter};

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
                crate::test_sdk::insert_fixture_parameter(
                    edit,
                    Parameter {
                        id: id.clone(),
                        name: name.into(),
                        runtime_id: runtime.into(),
                        minimum: 0.,
                        maximum: 1.,
                        default_value: 0.,
                        ..Default::default()
                    },
                )?;
            }
            Ok(())
        })?;
        let axes: Vec<_> = ids
            .iter()
            .map(|id| BindingAxis {
                parameter_id: id.clone(),
                keys: vec![0., 1.],
                ..Default::default()
            })
            .collect();
        let mut parameters: Vec<_> = ids
            .iter()
            .map(|id| EvaluatedParameter {
                id: id.clone(),
                value: 0.,
                ..Default::default()
            })
            .collect();
        parameters[0].value = 0.5;
        let hint = keyform_edit_hint(session.snapshot().document(), &parameters, &axes);
        assert!(hint.contains("\"Angle X\" (0.5)"));
        assert!(!hint.contains("ParamAngleY"));
        parameters[1].value = 0.25;
        let hint = keyform_edit_hint(session.snapshot().document(), &parameters, &axes);
        assert!(hint.contains("\"Angle X\" (0.5)"));
        assert!(hint.contains("\"ParamAngleY\" (0.25)"));
        parameters[0].value = 0.;
        parameters[1].value = 0.;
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
    BlendBinding(zipzi_core::BlendShapeBinding),
    SceneBinding(SceneBinding),
    Batch(Vec<EditOriginal>),
}
impl EditOriginal {
    fn restore(&self, edit: &mut zipzi_sdk::Commands<'_>) -> Result<()> {
        match self {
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
    pub slot: Option<usize>,
    pub rotation: bool,
    pub space: ControlSpace,
    pub warp: Option<WarpEdit>,
    pub mesh: Option<crate::mesh_edit::MeshEdit>,
    pub(crate) kept_children: Option<EditOriginal>,
}
#[derive(Clone)]
pub(crate) struct WarpEdit {
    transform: Transform,
    binding: Option<SceneBinding>,
    controller: zipzi_core::WarpBezier,
    stored_controller: Option<zipzi_core::WarpBezier>,
}
#[derive(Clone, Debug)]
pub(crate) struct ControlSpace {
    pub parent: Option<ControlGeometry>,
    pub parent_shape: Option<(usize, usize, bool)>,
    parent_points: Vec<f32>,
    bone_world: Option<zipzi_core::skeleton::BoneWorld>,
    rotation_basis: Option<[Vec2; 2]>,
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
    let active = document.context().active_binding.as_ref();
    let focus = document.context().parameter_focus.as_ref();
    let bindings: Vec<_> = doc
        .blend_bindings_for_target(&object.id)
        .filter(|b| doc.blend_binding_active(b))
        .collect();
    if bindings.is_empty() {
        return Ok(None);
    }
    for &b in &bindings {
        let table = doc.blend_key_table(&b.key_table_id).unwrap();
        if active.is_some_and(|r| r.kind == ObjectKind::BlendBinding && r.id == b.id)
            && focus.is_none_or(|r| r.id == table.parameter_id)
            || focus.is_some_and(|r| r.id == table.parameter_id)
        {
            let p = doc.parameter(&table.parameter_id).unwrap();
            let value = values[&p.id];
            let hint = || {
                format!(
                    "Set \"{}\" ({value}) to a stored BlendShape keyform before editing this object",
                    p.name
                )
            };
            let slot = table
                .keys
                .iter()
                .position(|k| (value - k).abs() < 1e-6)
                .ok_or_else(|| anyhow::anyhow!("{}", hint()))?;
            // Selecting the neutral sample explicitly chooses the underlying
            // base/ordinary form, even while other BlendShapes contribute.
            // Its stored zero delta is never a writable pose destination.
            if slot == table.base_key_idx {
                return Ok(None);
            }
            let weight = zipzi_core::evaluation::evaluate_blend_binding(doc, values, b)
                .into_iter()
                .find(|(i, _)| *i == slot)
                .map_or(0., |(_, w)| w);
            ensure!(
                weight >= 0.05,
                "BlendShape \"{}\" has insufficient effective influence ({weight}); adjust its constraints before editing",
                p.name
            );
            return Ok(Some((b, slot, weight)));
        }
    }
    let contributing: Vec<_> = bindings
        .iter()
        .copied()
        .filter(|b| !zipzi_core::evaluation::evaluate_blend_binding(doc, values, b).is_empty())
        .collect();
    // A newly opened model has no parameter focus. One contributing delta at
    // an exact stored key is already an unambiguous authoring destination.
    // Keep explicit binding choices above and ambiguous/mixed poses below.
    if active.is_none() && contributing.len() == 1 {
        let b = contributing[0];
        let table = doc.blend_key_table(&b.key_table_id).unwrap();
        if let Some(slot) = table
            .keys
            .iter()
            .position(|key| (values[&table.parameter_id] - key).abs() < 1e-6)
        {
            let weight = zipzi_core::evaluation::evaluate_blend_binding(doc, values, b)
                .into_iter()
                .find(|(i, _)| *i == slot)
                .map_or(0., |(_, w)| w);
            let p = doc.parameter(&table.parameter_id).unwrap();
            ensure!(
                weight >= 0.05,
                "BlendShape \"{}\" has insufficient effective influence ({weight}); adjust its constraints before editing",
                p.name
            );
            return Ok(Some((b, slot, weight)));
        }
    }
    let contributing: Vec<_> = contributing
        .iter()
        .map(|b| {
            let t = doc.blend_key_table(&b.key_table_id).unwrap();
            let p = doc.parameter(&t.parameter_id).unwrap();
            format!("\"{}\" ({})", p.name, values[&p.id])
        })
        .collect();
    ensure!(
        contributing.is_empty(),
        "Select a BlendShape keyform for {} before editing this object",
        contributing.join(", ")
    );
    Ok(None)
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
        let writable = |label, weight| -> Result<ControlDescription> {
            let mesh_weight = if object.kind == ObjectKind::Mesh {
                let mesh = doc
                    .mesh(&object.id)
                    .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
                if mesh.parent_id.is_some()
                    && !scene.skeleton.worlds.contains_key(mesh.parent())
                    && !scene.control(mesh.parent()).is_some_and(|c| c.enabled)
                {
                    return Ok(ControlDescription::ReadOnly(
                        "Parent space is unavailable".into(),
                    ));
                }
                Some(weight)
            } else {
                None
            };
            Ok(ControlDescription::Writable(WritableControl {
                label,
                mesh_weight,
            }))
        };
        if object.kind == ObjectKind::Mesh {
            match blend_edit_target(document, &doc, scene.parameter_values(), object) {
                Ok(Some((b, slot, weight))) => {
                    let table = doc.blend_key_table(&b.key_table_id).unwrap();
                    let p = doc.parameter(&table.parameter_id).unwrap();
                    return writable(
                        format!("BlendShape delta · {} = {}", p.name, table.keys[slot]),
                        weight,
                    );
                }
                Ok(None) => (),
                Err(error) => return Ok(ControlDescription::ReadOnly(error.to_string())),
            }
        } else if let Some(hint) = deformer_blend_edit_hint(&doc, scene, object) {
            return Ok(ControlDescription::ReadOnly(hint));
        }
        let describe_binding =
            |axes: &[zipzi_core::BindingAxis], matches: bool| -> Result<ControlDescription> {
                if !matches {
                    return Ok(ControlDescription::ReadOnly(keyform_edit_hint(
                        &doc,
                        &scene.source.viewport_frame.parameters,
                        axes,
                    )));
                }
                writable(
                    format!(
                        "Keyform · {}",
                        axes.iter()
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
                            .join(", ")
                    ),
                    1.,
                )
            };
        let at_keys = |axes: &[zipzi_core::BindingAxis], keys: &[f32]| {
            axes.iter().filter(|a| !a.parameter_id.is_empty()).count() == keys.len()
                && axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty())
                    .zip(keys)
                    .all(|(axis, key)| {
                        scene
                            .parameter_values()
                            .get(&axis.parameter_id)
                            .is_some_and(|value| (value - key).abs() < 1e-6)
                    })
        };
        match object.kind {
            ObjectKind::Mesh => {
                ensure!(doc.mesh(&object.id).is_some(), "Mesh no longer exists");
                if let Some(b) = doc
                    .binding_for_mesh(&object.id)
                    .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                {
                    return describe_binding(
                        &b.axes,
                        b.keyforms.iter().any(|f| at_keys(&b.axes, &f.keys)),
                    );
                }
            }
            ObjectKind::Deformer => {
                ensure!(
                    doc.transform(&object.id).is_some(),
                    "Deformer no longer exists"
                );
                if let Some(b) = doc
                    .binding_for_scene(&object.id)
                    .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                {
                    return describe_binding(
                        &b.axes,
                        b.track.samples().any(|f| at_keys(&b.axes, f.keys)),
                    );
                }
            }
            _ => bail!("This canvas object has no editable control points"),
        }
        writable("Base shape".into(), 1.)
    }
    /// Pointer gestures and keyboard edits share target validation and point mode.
    pub fn prepare_targets(
        document: &Document,
        scene: &CanvasScene,
        targets: &[ObjectRef],
        original_points: bool,
    ) -> Result<Vec<Self>> {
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
        targets
            .iter()
            .map(|object| {
                let mut target = Self::prepare(document, scene, object)?;
                if let Some(mesh) = &mut target.mesh {
                    mesh.original_points = original_points;
                }
                Ok(target)
            })
            .collect()
    }

    pub fn prepare(document: &Document, scene: &CanvasScene, object: &ObjectRef) -> Result<Self> {
        document.ensure_editable(std::slice::from_ref(object))?;
        let doc = document.model();
        let blend = if object.kind == ObjectKind::Mesh {
            blend_edit_target(document, &doc, scene.parameter_values(), object)?
        } else {
            if let Some(hint) = deformer_blend_edit_hint(&doc, scene, object) {
                bail!(hint);
            }
            None
        };
        let slot_for = |axes: &[zipzi_core::BindingAxis], points: Vec<Vec<f32>>| -> Result<usize> {
            points
                .iter()
                .position(|keys| {
                    keys.len() == axes.iter().filter(|a| !a.parameter_id.is_empty()).count()
                        && axes
                            .iter()
                            .filter(|a| !a.parameter_id.is_empty())
                            .zip(keys)
                            .all(|(a, k)| {
                                scene
                                    .source
                                    .viewport_frame
                                    .parameters
                                    .iter()
                                    .find(|p| p.id == a.parameter_id)
                                    .is_some_and(|p| (p.value - k).abs() < 1e-6)
                            })
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "{}",
                        keyform_edit_hint(&doc, &scene.source.viewport_frame.parameters, axes)
                    )
                })
        };
        let (original, ids, positions, slot, parent_id, rotation) = match object.kind {
            ObjectKind::Mesh => {
                let mesh = doc
                    .mesh(&object.id)
                    .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
                if let Some((binding, slot, _)) = blend {
                    let zipzi_core::DeltaKeyforms::Mesh(forms) = &binding.keyforms else {
                        unreachable!()
                    };
                    (
                        EditOriginal::BlendBinding(binding.clone()),
                        mesh.vertex_ids.clone(),
                        forms[slot].positions.clone(),
                        Some(slot),
                        mesh.parent().to_owned(),
                        false,
                    )
                } else if let Some(binding) = doc
                    .binding_for_mesh(&object.id)
                    .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                {
                    let slot = slot_for(
                        &binding.axes,
                        binding.keyforms.iter().map(|f| f.keys.clone()).collect(),
                    )?;
                    (
                        EditOriginal::MeshBinding(binding.clone()),
                        mesh.vertex_ids.clone(),
                        binding.keyforms[slot].positions.clone(),
                        Some(slot),
                        mesh.parent().to_owned(),
                        false,
                    )
                } else {
                    (
                        EditOriginal::Mesh(mesh.clone()),
                        mesh.vertex_ids.clone(),
                        mesh.base_positions.clone(),
                        None,
                        mesh.parent().to_owned(),
                        false,
                    )
                }
            }
            ObjectKind::Deformer => {
                let t = doc
                    .transform(&object.id)
                    .ok_or_else(|| anyhow::anyhow!("Deformer no longer exists"))?;
                let (original, slot, positions, rotation) = if let Some(binding) = doc
                    .binding_for_scene(&object.id)
                    .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                {
                    let slot = slot_for(
                        &binding.axes,
                        binding.track.samples().map(|s| s.keys.to_vec()).collect(),
                    )?;
                    let sample = binding.track.sample(slot);
                    let rotation = t.rotation().is_some();
                    let positions = if rotation {
                        vec![Vec2::new(
                            sample.rotation.origin.x as f32,
                            sample.rotation.origin.y as f32,
                        )]
                    } else {
                        sample.positions.to_vec()
                    };
                    (
                        EditOriginal::SceneBinding(binding.clone()),
                        Some(slot),
                        positions,
                        rotation,
                    )
                } else if let Some(w) = t.warp() {
                    (
                        EditOriginal::Transform(t.clone()),
                        None,
                        w.points.clone(),
                        false,
                    )
                } else {
                    let p = t.rotation().unwrap().pose.origin;
                    (
                        EditOriginal::Transform(t.clone()),
                        None,
                        vec![Vec2::new(p.x as f32, p.y as f32)],
                        true,
                    )
                };
                let ids = (0..positions.len() as u32).collect();
                (
                    original,
                    ids,
                    positions,
                    slot,
                    t.parent().to_owned(),
                    rotation,
                )
            }
            _ => bail!("This canvas object has no editable control points"),
        };
        let warp = if object.kind == ObjectKind::Deformer && !rotation {
            let transform = doc.transform(&object.id).unwrap().clone();
            // Keep undriven bindings in the write set; only the selected form
            // determines whether this gesture edits a keyform or the base Warp.
            let binding = doc.binding_for_scene(&object.id).cloned();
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
            Some(WarpEdit {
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
        let mesh = if object.kind == ObjectKind::Mesh {
            let native = doc.mesh(&object.id).unwrap();
            let values = scene
                .source
                .viewport_frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect();
            let local =
                zipzi_core::evaluation::authoring_mesh_positions(&*doc, &object.id, &values)
                    .map_err(|e| anyhow::anyhow!("{}", e.message))?;
            let geometry = scene
                .mesh(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Mesh preview is unavailable"))?;
            Some(crate::mesh_edit::MeshEdit {
                local,
                displayed: geometry.vertices.iter().map(|(_, p)| *p).collect(),
                weight: blend.map_or(1., |(_, _, w)| w),
                glue: scene.glue_map.clone(),
                original_points: false,
                skin_bases: crate::mesh_edit::skin_bases(&doc, native, scene)?,
                has_base_dependencies: matches!(&original, EditOriginal::Mesh(_))
                    && (native.skinning.is_some()
                        || doc.rig().is_some_and(|rig| {
                            rig.attachments.iter().any(|attachment| {
                                attachment.mesh_id == native.id
                                    && rig.attachment_has_static_positions(attachment)
                            })
                        })),
            })
        } else {
            None
        };
        Ok(Self {
            object: object.clone(),
            point_weights: Default::default(),
            original,
            ids,
            positions,
            slot,
            rotation,
            space: ControlSpace::new(document, scene, &parent_id)?,
            warp,
            mesh,
            kept_children: None,
        })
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
        let mesh = self.mesh.as_ref().unwrap();
        let mut positions = self.positions.clone();
        for &(slot, delta) in displacement {
            if delta.x == 0. && delta.y == 0. {
                continue;
            }
            if let Some(bases) = &mesh.skin_bases {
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
                let mut form = b.keyforms[self.slot.unwrap()].clone();
                form.positions = positions;
                edit.set_mesh_keyform(&b.id, form)?;
            }
            EditOriginal::BlendBinding(b) => {
                let mut b = b.clone();
                let zipzi_core::DeltaKeyforms::Mesh(forms) = &mut b.keyforms else {
                    unreachable!()
                };
                forms[self.slot.unwrap()].positions = positions;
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
        let change = if self.rotation {
            self.rotation_frame_change(change)?
        } else {
            change
        };
        if let Some(warp) = &self.warp {
            return self.preview_warp(edit, selected, change, warp);
        }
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
                EditOriginal::SceneBinding(b) => b.track.sample(self.slot.unwrap()).rotation,
                _ => bail!("Not a rotation deformer"),
            };
            let (minimum, maximum) = edit
                .read_document()?
                .transform(&self.object.id)
                .ok_or_else(|| anyhow::anyhow!("Deformer no longer exists"))?
                .rotation_scale_bounds();
            ensure!(
                (minimum..=maximum).contains(&(pose.scale * scale)),
                "Rotation scale must be between {minimum} and {maximum}"
            );
            ensure!(
                (-3600. ..=3600.).contains(&(pose.angle + angle)),
                "Rotation angle must be between -3600 and 3600 degrees"
            );
        }
        match &self.original {
            EditOriginal::Batch(_) => unreachable!("a control target has a single baseline"),
            EditOriginal::BlendBinding(_) => return self.write_mesh(edit, positions),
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
                let mut form = b.keyforms[self.slot.unwrap()].clone();
                form.positions = positions;
                edit.set_mesh_keyform(&b.id, form)?;
            }
            EditOriginal::Transform(t) => {
                if self.rotation {
                    let mut r = t.rotation().unwrap().clone();
                    update_rotation(&mut r.pose);
                    if self.kept_children.is_some() {
                        self.write_kept_children(edit, &zipzi_core::TransformData::Rotation(r))?;
                    } else {
                        let mut transform = t.clone();
                        transform.data = zipzi_core::TransformData::Rotation(r);
                        edit.replace_transform(transform)?;
                    }
                } else {
                    let mut transform = t.clone();
                    transform.warp_mut().unwrap().points = positions;
                    edit.replace_transform(transform)?;
                }
            }
            EditOriginal::SceneBinding(b) => {
                let form = match &b.track {
                    SceneTrack::Warp { keyforms, .. } => {
                        let mut f = keyforms[self.slot.unwrap()].clone();
                        f.positions = positions;
                        zipzi_core::SceneKeyform::Warp(f)
                    }
                    SceneTrack::Rotation { keyforms, .. } => {
                        let mut f = keyforms[self.slot.unwrap()].clone();
                        update_rotation(&mut f.rotation);
                        zipzi_core::SceneKeyform::Rotation(f)
                    }
                    _ => unreachable!(),
                };
                edit.set_scene_keyform(&b.id, form)?;
            }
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
    pub fn rotation_delta(&self, start: ModelPoint, end: ModelPoint) -> Result<f32> {
        let origin = self.to_model(self.positions[0]);
        let a = (start.y - origin.y).atan2(start.x - origin.x);
        let b = (end.y - origin.y).atan2(end.x - origin.x);
        let mut delta = (b - a).to_degrees();
        if delta > 180. {
            delta -= 360.
        }
        if delta < -180. {
            delta += 360.
        }
        Ok(delta)
    }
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
            let mut p = [p];
            let input = [p[0].x, p[0].y];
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
            p[0] = Vec2::new(output[0], output[1]);
            ModelPoint {
                x: p[0].x,
                y: p[0].y,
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

impl ControlEdit {
    /// A lattice brush leaves the Bezier controller and all authoring metadata intact.
    pub(crate) fn preview_lattice_displacements(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        displacement: &std::collections::HashMap<crate::ComponentRef, crate::ModelVector>,
    ) -> Result<()> {
        let original = self
            .warp
            .as_ref()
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
            let before = self.to_model(*point);
            *point = self.from_model(
                ModelPoint {
                    x: before.x + delta.x,
                    y: before.y + delta.y,
                },
                *point,
            )?;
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
    fn changed_weighted_point(&self, id: u32, p: Vec2, change: ControlChange) -> Result<Vec2> {
        let before = self.to_model(p);
        let after = change.apply_to(before);
        let weight = *self.point_weights.get(&id).unwrap_or(&1.);
        let desired = ModelPoint {
            x: before.x + (after.x - before.x) * weight,
            y: before.y + (after.y - before.y) * weight,
        };
        if desired == before {
            Ok(p)
        } else {
            self.from_model(desired, p)
        }
    }
    fn preview_warp(
        &self,
        edit: &mut zipzi_sdk::Commands<'_>,
        selected: &[u32],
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
                .map(|p| self.changed_point(p, change))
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
            && let Some((binding, slot)) = original.binding.as_ref().zip(self.slot)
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
        if self.slot.is_none() {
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
