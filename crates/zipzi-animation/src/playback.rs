//! Freeze the playback inputs once for both SDK sampling and offline export.
use zipzi_core::{state::DocumentState, Status};
use zipzi_eval::mixing::BoneFades;
pub use zipzi_eval::mixing::Envelope;
pub use zipzi_eval::model::*;

pub(crate) fn bone_fades(doc: &DocumentState, id: &str) -> BoneFades {
    use zipzi_core::{function::FunctionDef, skeleton::Channel};
    let mut fades = BoneFades::new();
    let Some(source) = doc.motion_source(id) else {
        return fades;
    };
    let Some(rig) = doc.rig() else { return fades };
    let has_fades =
        |track: &zipzi_core::state::TrackUse| track.fade_in.is_some() || track.fade_out.is_some();
    if !source.tracks.iter().any(has_fades) {
        return fades;
    }
    let indices: std::collections::HashMap<_, _> = rig
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (&b.id, i))
        .collect();
    let mut add = |application: &zipzi_core::function::Application,
                   track: &zipzi_core::state::TrackUse| {
        let Some((target, Channel::Bone(channel))) = application.target.skeletal_channel() else {
            return;
        };
        if let Some(&index) = indices.get(target) {
            fades
                .entry(index)
                .or_default()
                .insert(channel, [track.fade_in, track.fade_out]);
        }
    };
    for track in source.tracks.iter().filter(|t| has_fades(t)) {
        add(&track.application, track);
    }
    // A second export of a direct track inherits that call's timing.
    if let Some(FunctionDef::Composite(root)) = doc
        .function_program()
        .and_then(|p| p.definition(&source.function_id))
    {
        let outputs: std::collections::HashMap<_, _> = root
            .outputs
            .iter()
            .filter_map(|o| {
                source
                    .tracks
                    .get(&o.call_id)
                    .filter(|t| has_fades(t))
                    .map(|t| (&o.id, t))
            })
            .collect();
        for app in doc.function_applications(id) {
            if let Some(track) = outputs.get(&app.output_id) {
                add(app, track);
            }
        }
    }
    fades
}

/// Preserve exact replay ticks across the f32 editor and f64 host boundary.
pub fn editor_time(time: f32) -> f64 {
    zipzi_eval::time::key_time(time)
}

/// Share only tables that still match the logical input. Export may have
/// remapped the document IDs to stable names, requiring a new binding.
pub fn prepare_model(
    doc: &DocumentState,
    input: ModelInput,
    prior: Option<&CompiledModel>,
) -> Result<CompiledModel, Status> {
    let rig = doc.prepared_rig().map_err(Clone::clone)?;
    let evaluation = doc.prepared_evaluation().map_err(Clone::clone)?;
    let targets = (input.controls.needs_geometry()
        || input
            .motions
            .iter()
            .any(|m| GeometryTargets::needed(&m.channels)))
    .then(|| evaluation.geometry_targets(doc));
    input.prepare_with_bindings(prior, rig.map(|r| r.binding()), targets)
}

pub fn model_input(doc: &DocumentState) -> Result<ModelInput, Status> {
    collect_input(doc, None)
}

/// A plain viewport request has one motion, no expression triggers and
/// the whole rig. Child exports are lowered through their calling ports;
/// sliders also read the direct tracks of their own source motions.
pub fn motion_input(doc: &DocumentState, motion: &str) -> Result<ModelInput, Status> {
    if doc.motion(motion).is_none() {
        return Err(Status::error("MISSING_MOTION", motion));
    }
    collect_input(doc, Some(motion))
}

fn collect_input(doc: &DocumentState, selected: Option<&str>) -> Result<ModelInput, Status> {
    use zipzi_core::evaluation::EvaluationModel;
    let rig = doc.rig().cloned().unwrap_or_default();
    let (meshes, groups) = doc
        .prepared_evaluation()
        .map_err(Clone::clone)?
        .playback_geometry(doc);
    let mut controls = ControlInput::default();
    let ordered = rig.constraints.iter().filter(|c| {
        matches!(
            c.kind,
            zipzi_core::skeleton::ConstraintKind::Function { .. }
        )
    });
    let expressions = doc.expression_order().iter().filter(|_| selected.is_none());
    let stages = if ordered.clone().next().is_some()
        || expressions
            .clone()
            .any(|id| doc.expression_calls(id).next().is_some())
    {
        Some(
            doc.ordered_program()?
                .ok_or_else(|| unsupported("ordered calls"))?,
        )
    } else {
        None
    };
    if let Some(program) = &stages {
        for c in ordered {
            let root = format!("rig/{}", c.id);
            for app in &program
                .graph()
                .instances
                .get(&root)
                .ok_or_else(|| unsupported(&root))?
                .applications
            {
                let script = zipzi_eval::function::lower(
                    program.graph(),
                    &root,
                    [(app, MixMode::Additive)],
                )?;
                if controls.functions.insert(app.id.clone(), script).is_some() {
                    return Err(unsupported(&app.id));
                }
            }
        }
    }
    if let Some(program) = doc.function_program() {
        let mut apps = program.playback_controls().collect::<Vec<_>>();
        for app in doc.function_applications("character") {
            if app.target.control_id().is_some() || doc.is_ordinary_scene_application(app) {
                continue;
            }
            if app.bone_channel().is_none()
                && zipzi_core::function::constraint_input(app).is_none()
                && app.slot_color().is_none()
                && app.target.selection().is_none()
            {
                return Err(unsupported(format!("character output {}", app.id)));
            }
            apps.push((
                app,
                program
                    .character_mix(&app.output_id)
                    .unwrap_or(MixMode::Override),
            ));
        }
        if !apps.is_empty() {
            controls.functions.insert(
                "character".into(),
                zipzi_eval::function::lower(program.graph(), "character", apps)?,
            );
        }
    }
    let mut motions = vec![];
    let requested = |id: &str| {
        selected.is_none_or(|clip| {
            clip == id
                || rig.constraints.iter().any(|c| {
                    matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Slider { .. })
                        && c.target == id
                })
        })
    };
    for id in doc.motion_order().iter().filter(|id| requested(id)) {
        let m = doc
            .motion(id)
            .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
        let mode = doc.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(id));
        if doc.function_applications(id).next().is_some() {
            let program = doc.function_program().ok_or_else(|| unsupported(id))?;
            controls.functions.insert(
                id.clone(),
                zipzi_eval::function::lower(
                    program.graph(),
                    id,
                    doc.function_applications(id).map(|app| (app, mode)),
                )?,
            );
        }
        let mut events = m.events.to_vec();
        events.sort_by(|a, b| a.time.total_cmp(&b.time));
        motions.push(MotionInput {
            id: id.clone(),
            mode,
            name: m.name.clone(),
            duration: m.duration,
            fps: m.fps,
            looping: m.looping,
            fade_in: m.fade_in,
            fade_out: m.fade_out,
            bone_fades: bone_fades(doc, id),
            scalar_tracks: m.tracks.to_vec(),
            restricted: m.restricted_beziers,
            events,
            channels: m
                .skeletal
                .as_ref()
                .map(|s| s.channels.clone())
                .unwrap_or_default(),
        });
    }
    let registrations = doc
        .motion_groups()
        .iter()
        .flat_map(|g| {
            g.entries
                .iter()
                .map(|entry| (Some(g.id.clone()), entry.clone()))
        })
        .chain(doc.motion_roots().iter().map(|v| (None, v.clone())))
        .filter(|(_, entry)| requested(&entry.clip_id))
        .collect();
    if !doc.transform_order().is_empty()
        || !doc.glue_order().is_empty()
        || !doc.offscreen_order().is_empty()
        || !doc.scene_binding_order().is_empty()
        || !doc.blend_binding_order().is_empty()
        || !doc.parameter_order().is_empty()
        || !doc.part_order().is_empty()
        || !controls.functions.is_empty()
        || motions.iter().any(|m| !m.scalar_tracks.is_empty())
        || expressions.clone().next().is_some()
        || doc.pose().is_some()
        || doc.physics().is_some()
    {
        controls.group_parts = doc
            .prepared_evaluation()
            .map_err(Clone::clone)?
            .playback_group_parts();
        for id in doc.sorted_transforms() {
            controls.transforms.push(
                doc.get_transform(&id)
                    .ok_or_else(|| unsupported(&id))?
                    .clone(),
            );
        }
        for id in doc.scene_binding_order() {
            controls.scene_bindings.push(
                doc.get_scene_binding(id)
                    .ok_or_else(|| unsupported(id))?
                    .clone(),
            );
        }
        for id in doc.glue_order() {
            controls
                .glue
                .push(doc.get_glue(id).ok_or_else(|| unsupported(id))?.clone());
        }
        for id in doc.offscreen_order() {
            controls.offscreens.push(
                doc.get_offscreen(id)
                    .ok_or_else(|| unsupported(id))?
                    .clone(),
            );
        }
        for id in doc.blend_binding_order() {
            let b = doc.get_blend_binding(id).ok_or_else(|| unsupported(id))?;
            if !doc.blend_binding_active(b) {
                continue;
            }
            controls.blend_tables.insert(
                b.key_table_id.clone(),
                doc.get_blend_key_table(&b.key_table_id)
                    .ok_or_else(|| unsupported(id))?
                    .clone(),
            );
            for key in &b.constraint_ids {
                controls.blend_constraints.insert(
                    key.clone(),
                    doc.get_blend_constraint(key)
                        .ok_or_else(|| unsupported(id))?
                        .clone(),
                );
            }
            controls.blends.push(b.clone());
        }
        for id in doc.binding_order() {
            if let Some(b) = doc.get_binding(id) {
                controls.bindings.push(b.clone());
            } else {
                return Err(unsupported(format!("missing mesh table {id}")));
            }
        }
        controls.parameters = doc
            .parameter_order()
            .iter()
            .map(|id| doc.parameter(id).unwrap().clone())
            .collect();
        for id in doc.part_order() {
            controls.parts.push(doc.get_part(id).unwrap().clone());
            if let Some(p) = doc.real_parameter_for_part(id) {
                controls.part_parameters.insert(id.clone(), p.id.clone());
            }
        }
        for id in expressions {
            let e = doc.expression_payload(id).ok_or_else(|| unsupported(id))?;
            if doc.expression_calls(id).next().is_some() {
                let graph = stages.as_ref().ok_or_else(|| unsupported(id))?.graph();
                let root = format!("expression/{id}");
                let applications = &graph
                    .instances
                    .get(&root)
                    .ok_or_else(|| unsupported(id))?
                    .applications;
                let linked = doc
                    .expression_calls(id)
                    .flat_map(|c| c.outputs.keys())
                    .collect::<std::collections::HashSet<_>>();
                let apps =
                    applications.iter().filter(|a| {
                        linked.contains(&a.id)
                            && matches!(
                                a.target,
                                zipzi_contract::function::Target::Expression {
                                    parameter:
                                        zipzi_contract::document::ExpressionTarget::Resolved { .. },
                                    ..
                                }
                            )
                    });
                let script = zipzi_eval::function::lower(
                    graph,
                    &root,
                    apps.map(|a| (a, MixMode::Override)),
                )?;
                controls.functions.insert(root, script);
            }
            for row in &e.entries {
                if let Some(curve) = doc.expression_curve(id, &row.id) {
                    let Some(zipzi_contract::function::Domain::Seconds {
                        fps,
                        restricted_beziers,
                        ..
                    }) = curve.signature.map(|s| s.domain)
                    else {
                        return Err(unsupported(&row.id));
                    };
                    controls.expression_curves.insert(
                        row.id.clone(),
                        zipzi_contract::function::playback::Operator::Curve {
                            before_first: curve.before_first,
                            initial: curve.initial.clone(),
                            segments: curve.segments.to_vec(),
                            fps,
                            restricted: restricted_beziers,
                        },
                    );
                }
            }
            controls.expressions.push(e);
        }
        let members = |name| {
            doc.motion_effect(name)
                .into_iter()
                .flat_map(|g| g.members().map(|(_, id)| id.to_owned()))
                .collect()
        };
        controls.blink = members("EyeBlink");
        controls.blink_members = doc
            .motion_effect("EyeBlink")
            .into_iter()
            .flat_map(|g| g.all_members().map(|(_, id)| id.to_owned()))
            .collect();
        controls.blink_timing = doc.editor_state().blink_timing;
        controls.breath = doc.breath_preview_parameters().to_vec();
        controls.breath_preset = doc.editor_state().breath_preset;
        controls.pose = doc.pose_projection()?.map(|p| p.groups).unwrap_or_default();
        controls.pose_fade = doc.pose().as_deref().and_then(|p| p.fade_in).unwrap_or(0.5);
        controls.physics = doc
            .physics_projection()?
            .filter(|p| !p.groups.is_empty())
            .map(|p| p.executable);
        controls.lip = members("LipSync");
    }
    Ok(ModelInput {
        metadata: Metadata {
            canvas: doc.setup().source_canvas,
            expression_registrations: expression_registrations(doc, &controls),
            groups: doc
                .motion_groups()
                .iter()
                .map(|g| (g.id.clone(), g.name.clone()))
                .collect(),
            hit_areas: doc.model3_settings().hit_areas.as_ref().map(|areas| {
                areas
                    .iter()
                    .map(|a| HitRegistration {
                        id: a.id.clone(),
                        name: a.name.clone(),
                        target: a.mesh.clone(),
                    })
                    .collect()
            }),
        },
        controls,
        namespace: doc.id().to_owned(),
        rig,
        meshes,
        groups,
        textures: doc.asset_order().to_vec(),
        motions,
        registrations,
    })
}

// Restore repeated model3 references from import provenance, without cloning
// programs or adding source JSON to the game package. Project edits own the
// current names and contents. Append newly authored or discovered assets once.
fn expression_registrations(
    doc: &DocumentState,
    controls: &ControlInput,
) -> Vec<ExpressionRegistration> {
    let assets = &controls.expressions;
    if assets.is_empty() {
        return vec![];
    }
    let mut seen = vec![false; assets.len()];
    let mut records = Vec::new();
    if let Some(ids) = doc.source_expression_ids() {
        let indices: std::collections::HashMap<_, _> = assets
            .iter()
            .enumerate()
            .map(|(i, asset)| (asset.id.as_str(), i))
            .collect();
        for (ordinal, id) in ids.iter().enumerate() {
            let Some(&asset) = indices.get(id.as_str()) else {
                continue;
            };
            let id = if std::mem::replace(&mut seen[asset], true) {
                format!("expression/registration/{ordinal}")
            } else {
                assets[asset].id.clone()
            };
            records.push(ExpressionRegistration { id, asset });
        }
    }
    for (asset, entry) in assets.iter().enumerate() {
        if !seen[asset] {
            records.push(ExpressionRegistration {
                id: entry.id.clone(),
                asset,
            });
        }
    }
    records
}

#[path = "playback_ids.rs"]
mod ids;
pub use ids::identify_spine;
