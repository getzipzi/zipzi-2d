//! Character applications, discrete selections and private deformation fields.
use super::*;

impl GraphEditor<'_> {
    pub(super) fn set_step(
        &mut self,
        update: ApplicationUpdate,
        app: String,
        property: StepTarget,
        axis: String,
        coordinate: f32,
        value: StepValue,
    ) -> Result<(), Status> {
        if let StepTarget::Sequence { mesh } = &property {
            return Err(Status::error("READ_ONLY_SEQUENCE", mesh));
        }
        let key = StepKey {
            id: id(),
            coordinate,
            value,
        };
        if character_links(self.graph)?.0.iter().any(|a| a.id == app) {
            let (call, FunctionDef::Steps(track), _) = owned_property(
                self.graph,
                &app,
                |a| a.target.selection() == Some(&property),
                "MISSING_STEP_TRACK",
            )?
            else {
                return Err(Status::error("MISSING_STEP_TRACK", &app));
            };
            if call
                .arguments
                .get(StepTrack::INPUT)
                .and_then(Argument::input)
                != Some(&axis)
            {
                return Err(Status::error("STALE_FUNCTION_SOURCE", &app));
            }
            let i = track.keys.partition_point(|k| k.coordinate < coordinate);
            if let Some(prev) = track.keys.get_mut(i).filter(|k| k.coordinate == coordinate) {
                prev.value = key.value;
            } else {
                track.keys.insert(i, key);
            }
        } else {
            let call = id();
            let function = id();
            insert(
                self.graph,
                function.clone(),
                FunctionDef::Steps(StepTrack { keys: vec![key] }),
            )?;
            definition_mut(self.graph, CHARACTER_INSTANCE)?
                .calls
                .push(curve_call(call.clone(), function, axis));
            apply_character(
                update,
                self.graph,
                &mut self.writes,
                app,
                call,
                StepTrack::OUTPUT.into(),
                Target::Property {
                    key: PropertyKey::Selection { member: property },
                    contribution: Contribution::Selection,
                },
                None,
            )?;
        }
        Ok(())
    }

    pub(super) fn remove_step(&mut self, id: String, key: String) -> Result<(), Status> {
        if let Some(StepTarget::Sequence { mesh }) = character_links(self.graph)?
            .0
            .iter()
            .find(|app| app.id == id)
            .and_then(|app| app.target.selection())
        {
            return Err(Status::error("READ_ONLY_SEQUENCE", mesh));
        }
        let (_, FunctionDef::Steps(track), _) = owned_property(
            self.graph,
            &id,
            |a| a.target.selection().is_some(),
            "MISSING_STEP_TRACK",
        )?
        else {
            return Err(Status::error("MISSING_STEP_TRACK", &id));
        };
        let index = track
            .keys
            .iter()
            .position(|k| k.id == key)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_KEY", &key))?;
        if track.keys.len() == 1 {
            return Err(Status::error("LAST_FUNCTION_KEY", &key));
        }
        track.keys.remove(index);
        Ok(())
    }

    pub(super) fn add_deform_grid(
        &mut self,
        update: ApplicationUpdate,
        app: String,
        mesh: String,
        axes: Vec<crate::BindingAxis>,
    ) -> Result<(), Status> {
        let call = id();
        let function = id();
        let (grid, arguments) = crate::function::deform::create(&function, axes)?;
        insert(self.graph, function.clone(), FunctionDef::Table(grid))?;
        definition_mut(self.graph, CHARACTER_INSTANCE)?
            .calls
            .push(Call {
                id: call.clone(),
                function_id: function,
                arguments,
                weights: None,
            });
        apply_character(
            update,
            self.graph,
            &mut self.writes,
            app,
            call,
            "offsets".into(),
            Target::Property {
                key: PropertyKey::MeshGeometry { mesh },
                contribution: Contribution::Offset,
            },
            None,
        )?;
        Ok(())
    }

    pub(super) fn set_deform_cell(
        &mut self,
        id: String,
        samples: BTreeMap<String, String>,
        mut offsets: Vec<crate::skeleton::MeshVertexOffset>,
    ) -> Result<(), Status> {
        offsets.sort_unstable_by_key(|o| o.vertex_id);
        let (_, grid, port) = deform_mut(self.graph, &id)?;
        let slot =
            GridLayout::new(&grid.axes).resolve_address(&samples, grid.outputs[&port].cells())?;
        grid.offsets_mut(&port).unwrap()[slot] = Arc::new(offsets);
        validate_table(&id, grid)?;
        Ok(())
    }

    pub(super) fn set_scene_scalar(
        &mut self,
        update: ApplicationUpdate,
        key: PropertyKey,
        source: Option<FunctionOutput>,
    ) -> Result<(), Status> {
        if !key.is_scene_output() {
            return Err(Status::error(
                "INVALID_PROPERTY_ADDRESS",
                CHARACTER_INSTANCE,
            ));
        }
        let target = Target::Property {
            contribution: key.motion_contribution().unwrap(),
            key,
        };
        let previous = character_links(self.graph)?
            .0
            .iter()
            .find(|a| a.target == target)
            .map(|a| a.id.clone());
        if let Some(FunctionOutput { call, output }) = source {
            apply_character(
                update,
                self.graph,
                &mut self.writes,
                previous.unwrap_or_else(id),
                call,
                output,
                target,
                None,
            )?;
        } else {
            remove_character(
                self.graph,
                &mut self.writes,
                previous.ok_or_else(|| Status::error("MISSING_APPLICATION", CHARACTER_INSTANCE))?,
                CharacterTarget::SceneScalar,
            )?;
        }
        Ok(())
    }

    pub(super) fn move_control(
        &mut self,
        id: String,
        before: Option<String>,
    ) -> Result<(), Status> {
        let apps = targets_mut(self.graph, self.catalog, CHARACTER_INSTANCE)?;
        let index = control_index(apps, &id)?;
        if before.as_deref() == Some(id.as_str()) {
            return Ok(());
        }
        let app = apps.remove(index);
        let at = if let Some(before) = before {
            let at = control_index(apps, &before)?;
            if apps[at].target.control_id() != app.target.control_id() {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &before));
            }
            at
        } else {
            apps.iter()
                .rposition(|a| a.target.control_id() == app.target.control_id())
                .map_or(index, |i| i + 1)
        };
        apps.insert(at, app);
        Ok(())
    }
}

pub(super) fn apply_character(
    update: ApplicationUpdate,
    graph: &mut FunctionGraph,
    writes: &mut BatchWrites,
    app_id: String,
    call: String,
    output: String,
    target: Target,
    mut weight: Option<Argument>,
) -> Result<(), Status> {
    let (apps, exports) = character_links(graph)?;
    let previous = apps.iter().position(|a| a.id == app_id);
    if previous.is_none()
        && (matches!(target, Target::Property{key:PropertyKey::Bone{channel:c,..},..} if c!=BoneChannel::Rotation)
            || matches!(
                target,
                Target::Property {
                    key: PropertyKey::MeshAppearance { .. },
                    contribution: Contribution::Offset
                }
            ))
        && apps.iter().any(|a| a.target == target)
    {
        return Err(Status::error("BINDING_CONFLICT", &app_id));
    }
    let mut output_id = None;
    if previous.is_none() && update != ApplicationUpdate::Whole {
        return Err(Status::error("MISSING_FUNCTION_APPLICATION", &app_id));
    }
    if let Some(i) = previous {
        if !(apps[i].target.control_id().is_some() && target.control_id().is_some())
            && !((apps[i].bone_channel().is_some()
                || apps[i].mesh_appearance().is_some()
                || matches!(&target,Target::Property{key,..} if key.is_scene_output()))
                && apps[i].target == target)
        {
            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app_id));
        }
        let old = &apps[i];
        writes.release_weight(old);
        match update {
            ApplicationUpdate::Whole => {}
            ApplicationUpdate::Source => {
                weight = old.weight.clone();
            }
            ApplicationUpdate::Weight => {
                apps[i].weight = weight;
                return Ok(());
            }
        }
        let export = exports
            .iter_mut()
            .find(|e| e.id == old.output_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &old.output_id))?;
        if export.call_id == call && export.output_id == output {
            output_id = Some(export.id.clone());
        } else if !apps
            .iter()
            .any(|a| a.id != app_id && a.output_id == old.output_id)
        {
            writes.release_control_source(&export.call_id);
            export.call_id.clone_from(&call);
            export.output_id.clone_from(&output);
            output_id = Some(export.id.clone());
        }
    }
    // A shared export belongs to all its readers. Split only the
    // application being rewired, leaving its siblings on the old port.
    let output_id = output_id.unwrap_or_else(|| {
        let key = if exports.iter().any(|e| e.id == app_id) {
            id()
        } else {
            app_id.clone()
        };
        exports.push(Export {
            id: key.clone(),
            call_id: call,
            output_id: output,
        });
        key
    });
    let app = Application {
        id: app_id,
        output_id,
        target,
        weight,
    };
    if let Some(i) = previous {
        apps[i] = app
    } else {
        apps.push(app)
    }
    Ok(())
}

pub(super) fn set_setup_channel(
    graph: &mut FunctionGraph,
    object: String,
    channel: Channel,
    source: Option<FunctionOutput>,
    missing: &'static str,
) -> Result<(), Status> {
    let target = Target::skeletal(object.clone(), channel);
    let (apps, exports) = character_links(graph)?;
    let previous = apps.iter().position(|a| a.target == target);
    let mut export = None;
    if let Some(index) = previous {
        let old = &apps[index];
        if !apps
            .iter()
            .any(|a| a.id != old.id && a.output_id == old.output_id)
        {
            let i = exports
                .iter()
                .position(|e| e.id == old.output_id)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &old.output_id))?;
            if source.is_none() {
                exports.remove(i);
            } else {
                export = Some(i);
            }
        }
    }
    match source {
        Some(FunctionOutput { call, output }) => {
            let key = if let Some(slot) = export {
                exports[slot].call_id = call;
                exports[slot].output_id = output;
                exports[slot].id.clone()
            } else {
                let key = id();
                exports.push(Export {
                    id: key.clone(),
                    call_id: call,
                    output_id: output,
                });
                key
            };
            if let Some(i) = previous {
                apps[i].output_id = key;
            } else {
                apps.push(Application {
                    id: id(),
                    output_id: key,
                    target,
                    weight: None,
                });
            }
        }
        None => {
            let i = previous.ok_or_else(|| Status::error(missing, &object))?;
            apps.remove(i);
        }
    }
    Ok(())
}
pub(super) enum CharacterTarget {
    SceneScalar,
    Deform,
    Control,
    Bone,
    MeshAppearance,
    Discrete,
}

pub(super) fn remove_character(
    graph: &mut FunctionGraph,
    writes: &mut BatchWrites,
    id: String,
    target: CharacterTarget,
) -> Result<(), Status> {
    let (apps, exports) = character_links(graph)?;
    let index = match target {
        CharacterTarget::SceneScalar => apps
            .iter()
            .position(|a| {
                a.id == id && matches!(&a.target,Target::Property{key,..} if key.is_scene_output())
            })
            .ok_or_else(|| Status::error("MISSING_APPLICATION", &id))?,
        CharacterTarget::Control => control_index(apps, &id)?,
        CharacterTarget::Deform => apps
            .iter()
            .position(|a| a.id == id && a.mesh_deform().is_some())
            .ok_or_else(|| Status::error("MISSING_DEFORM_GRID", &id))?,
        CharacterTarget::MeshAppearance => apps
            .iter()
            .position(|a| a.id == id && a.mesh_appearance().is_some())
            .ok_or_else(|| Status::error("MISSING_APPEARANCE_APPLICATION", &id))?,
        CharacterTarget::Bone => apps
            .iter()
            .position(|a| a.id == id && a.bone_channel().is_some())
            .ok_or_else(|| Status::error("MISSING_BONE_APPLICATION", &id))?,
        CharacterTarget::Discrete => apps
            .iter()
            .position(|a| {
                a.id == id
                    && matches!(
                        a.target,
                        Target::Property {
                            key: PropertyKey::Selection { .. },
                            contribution: Contribution::Selection
                        }
                    )
            })
            .ok_or_else(|| Status::error("MISSING_DISCRETE_APPLICATION", &id))?,
    };

    let app = apps.remove(index);
    writes.release_weight(&app);
    if !apps.iter().any(|a| a.output_id == app.output_id) {
        let slot = exports
            .iter()
            .position(|e| e.id == app.output_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
        writes.release_control_source(&exports.remove(slot).call_id);
    }
    Ok(())
}

fn control_index(apps: &[Application], id: &str) -> Result<usize, Status> {
    apps.iter()
        .position(|a| a.id == id && a.target.control_id().is_some())
        .ok_or_else(|| Status::error("MISSING_CONTROL_APPLICATION", id))
}
