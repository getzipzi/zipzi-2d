use super::{
    graph::{Graph, Node},
    invalid,
    model::{edit, id},
    Result,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use zipzi_core::document::PhysicsAssetImport;
use zipzi_core::document::ReferenceEntryAllocation;
use zipzi_core::{
    document::{
        CdiCombinedSet, CdiParameterEntry, CdiParameterGroup, CdiParameterRef, CdiPartEntry,
        DisplayInfo, DisplayInfoOrigin, PhysicsAsset, ReferenceEntry,
    },
    draw_order::DrawOrderGroup,
    physics::PhysicsDefinition,
    state::DocumentBuilder,
};
pub fn read(g: &Graph<'_>, root: Node<'_>, document: &mut DocumentBuilder) -> Result<()> {
    if let Some(effect_set) = g.field(g.req(root, "modelInfo")?, "_effectParameterGroups")? {
        let mut groups = Vec::new();
        for entry in g.list(effect_set, "_parameterGroups")? {
            let key = g.req(entry, "key")?;
            let name = match key.attribute("v").unwrap_or("") {
                "EYE_BLINK" => "EyeBlink",
                "LIPSYNC" => "LipSync",
                name => {
                    return Err(invalid(format!(
                        "Unsupported effect parameter group {name}"
                    )))
                }
            };
            let parameters = g
                .list(entry, "value")?
                .iter()
                .map(|n| {
                    zipzi_core::document::ReferenceEntry::new(
                        zipzi_core::document::ModelTargetRef::Resolved {
                            object_id: n.attribute("uuid").unwrap_or("").to_string(),
                        },
                    )
                })
                .collect();
            groups.push(zipzi_core::document::ModelParameterGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.into(),
                parameters,
                extensions: Default::default(),
            });
        }
        let mut settings = document.model3_settings().clone();
        settings.groups = Some(groups);
        edit(document.set_model3_settings(settings))?;
    }
    let root_group = g.guid(g.req(root, "rootParameterGroup")?, "guid")?;
    let mut groups = Vec::new();
    let mut group_nodes = HashMap::new();
    for n in g.list(g.req(root, "parameterGroupSet")?, "_groups")? {
        let guid = g.guid(n, "guid")?;
        group_nodes.insert(guid.clone(), n);
        if guid == root_group {
            continue;
        }
        let parent = g.guid(n, "parentGroupGuid")?;
        groups.push(CdiParameterGroup {
            id: guid,
            runtime_id: g.runtime(n)?,
            name: g.text(n, "name")?,
            parent_id: (parent != root_group && !parent.is_empty()).then_some(parent),
            extensions: Default::default(),
        });
    }
    let mut parameters = Vec::new();
    let mut parameter_links = HashMap::new();
    for n in g.list(g.req(root, "parameterSourceSet")?, "_sources")? {
        let parameter_id = g.guid(n, "guid")?;
        let parent = g.guid(n, "parentGroupGuid")?;
        parameters.push(CdiParameterEntry::Resolved {
            parameter_id: parameter_id.clone(),
            group_id: (parent != root_group && !parent.is_empty()).then_some(parent),
            extensions: Default::default(),
        });
        parameter_links.insert(parameter_id, g.optional(n, "combined", false)?);
    }
    let (palette_order, combined_parameters) =
        parameter_palette(g, &root_group, &group_nodes, &parameter_links)?;
    parameters.sort_by_key(|entry| match entry {
        CdiParameterEntry::Resolved { parameter_id, .. } => palette_order
            .get(parameter_id)
            .copied()
            .unwrap_or(usize::MAX),
        CdiParameterEntry::Unresolved { .. } => usize::MAX,
    });
    edit(
        document.replace_display_info(DisplayInfo {
            origin: DisplayInfoOrigin::Imported,
            parameters: Some(parameters),
            parameter_groups: Some(groups),
            combined_parameters: (!combined_parameters.is_empty()).then_some(combined_parameters),
            parts: Some(
                document
                    .part_order()
                    .iter()
                    .map(|id| CdiPartEntry::Resolved {
                        part_id: id.clone(),
                        extensions: Default::default(),
                    })
                    .collect(),
            ),
            ..Default::default()
        }),
    )?;
    let parts = g.list(g.req(root, "partSourceSet")?, "_sources")?;
    let root_part = g.guid(g.req(root, "rootPart")?, "guid")?;
    let by_id: HashMap<_, _> = parts
        .iter()
        .map(|n| Ok((g.guid(*n, "guid")?, *n)))
        .collect::<Result<_>>()?;
    let mut owners = HashSet::from([root_part.clone()]);
    for n in &parts {
        if g.optional(*n, "enableDrawOrderGroup", false)? {
            owners.insert(g.guid(*n, "guid")?);
        }
    }
    fn children(
        g: &Graph<'_>,
        part: &str,
        parts: &HashMap<String, Node<'_>>,
        owners: &HashSet<String>,
        doc: &DocumentBuilder,
        visited: &mut HashSet<String>,
    ) -> Result<Vec<String>> {
        if !visited.insert(part.into()) {
            return Err(invalid("Cyclic Part child list"));
        }
        let mut items = Vec::new();
        for n in g
            .list(
                *parts
                    .get(part)
                    .ok_or_else(|| invalid("Missing drawing group Part"))?,
                "_childGuids",
            )?
            .iter()
            .rev()
        {
            let guid = n.attribute("uuid").unwrap_or("");
            if doc.mesh(guid).is_some() {
                items.push(guid.into());
            } else if doc.part(guid).is_some() {
                if owners.contains(guid) {
                    items.push(guid.into());
                } else {
                    items.extend(children(g, guid, parts, owners, doc, visited)?);
                }
            }
        }
        visited.remove(part);
        Ok(items)
    }
    let mut order = vec![root_part.clone()];
    order.extend(
        parts
            .iter()
            .filter_map(|n| g.guid(*n, "guid").ok())
            .filter(|id| id != &root_part && owners.contains(id)),
    );
    let mut draw_groups = Vec::new();
    for owner in order {
        let items = children(g, &owner, &by_id, &owners, document, &mut HashSet::new())?;
        draw_groups.push(DrawOrderGroup {
            owner: if owner == root_part {
                String::new()
            } else {
                owner
            },
            items,
            min_order: -32768,
            max_order: 32767,
        });
    }
    edit(document.set_draw_order_groups(Some(draw_groups)))?;
    cursor_preview(g, root, document)?;
    physics(g, root, document)
}

fn parameter_palette(
    g: &Graph<'_>,
    root: &str,
    groups: &HashMap<String, Node<'_>>,
    links: &HashMap<String, bool>,
) -> Result<(HashMap<String, usize>, Vec<CdiCombinedSet>)> {
    let mut order = HashMap::new();
    let mut combined = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = vec![(root.to_owned(), None)];
    while let Some((id, sibling)) = pending.pop() {
        if let Some(group) = groups.get(&id) {
            if !seen.insert(id) {
                return Err(invalid("Repeated parameter palette group"));
            }
            let mut next = None;
            for node in g.list(*group, "_childGuids")?.into_iter().rev() {
                if let Some(id) = node.attribute("uuid") {
                    pending.push((id.to_owned(), next.replace(id.to_owned())));
                }
            }
        } else if let Some(&linked) = links.get(&id) {
            if order.insert(id.clone(), order.len()).is_some() {
                return Err(invalid("Repeated parameter palette entry"));
            }
            if linked {
                if let Some(sibling) = sibling.filter(|sibling| links.contains_key(sibling)) {
                    combined.push(CdiCombinedSet {
                        id: uuid::Uuid::new_v4().to_string(),
                        members: [id, sibling]
                            .into_iter()
                            .map(|parameter_id| {
                                ReferenceEntry::new(CdiParameterRef::Resolved { parameter_id })
                            })
                            .collect(),
                    });
                }
            }
        }
    }
    Ok((order, combined))
}

fn cursor_preview(g: &Graph<'_>, root: Node<'_>, document: &mut DocumentBuilder) -> Result<()> {
    use zipzi_core::document::{CursorPreviewAxis as Axis, CursorPreviewBinding};
    let Some(viewer) = g.field(root, "modelViewerSetting")? else {
        return Ok(());
    };
    let entries = g.list(viewer, "trackCursorSettings")?;
    if entries.is_empty() {
        return Ok(());
    }
    let mut bindings = BTreeMap::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let id = g.guid(entry, "guid")?;
        // Cubism reconciles the list against existing parameters, keeping the first match.
        if document.parameter(&id).is_none() || !seen.insert(id.clone()) {
            continue;
        }
        let axis = match g.req(entry, "value")?.attribute("v") {
            Some("X") => Axis::X,
            Some("Y") => Axis::Y,
            Some("X_R") => Axis::RightX,
            Some("Y_R") => Axis::RightY,
            Some("NONE") => Axis::Disabled,
            other => return Err(invalid(format!("Unknown cursor tracking input {other:?}"))),
        };
        let weight: f32 = g.optional(entry, "weight", 1.)?;
        if !(-1. ..=1.).contains(&weight) {
            return Err(invalid("Cursor tracking weight must be between -1 and 1"));
        }
        if axis != Axis::Disabled || weight != 1. {
            bindings.insert(
                id,
                CursorPreviewBinding {
                    axis,
                    influence_percent: crate::cursor_preview::percent(weight),
                    reversed: weight.is_sign_negative(),
                },
            );
        }
    }
    for id in document
        .parameter_order()
        .iter()
        .filter(|id| !seen.contains(*id))
    {
        let parameter = document.parameter(id).unwrap();
        if let Some(binding) = CursorPreviewBinding::standard(&parameter.runtime_id) {
            bindings.insert(id.clone(), binding);
        }
    }
    let mut state = document.editor_state().clone();
    state.cursor_preview_bindings = Some(bindings);
    edit(document.replace_editor_state(state))
}

fn physics(g: &Graph<'_>, root: Node<'_>, document: &mut DocumentBuilder) -> Result<()> {
    let set = g.req(root, "physicsSettingsSourceSet")?;
    let settings = g.list(set, "_sourceCubismPhysics")?;
    if settings.is_empty() {
        return Ok(());
    }
    let mut rigs = Vec::new();
    let mut dictionary = Vec::new();
    let mut parameter_bindings = BTreeMap::new();
    let mut input_count = 0;
    let mut output_count = 0;
    let mut vertex_count = 0;
    for n in settings {
        let runtime = g.runtime(n)?;
        dictionary.push(json!({"Id":runtime,"Name":g.text(n,"name")?}));
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let kind = |n| -> Result<&str> {
            match g.req(n, "type")?.attribute("v").unwrap_or("") {
                "SRC_TO_X" => Ok("X"),
                "SRC_TO_Y" => Ok("Y"),
                "SRC_TO_G_ANGLE" => Ok("Angle"),
                name => Err(invalid(format!("Unknown physics axis {name}"))),
            }
        };
        for input in g.list(n, "inputs")? {
            let guid = g.guid(input, "source")?;
            let p = document
                .parameter(&guid)
                .ok_or_else(|| invalid("Physics source identity mismatch"))?;
            parameter_bindings.insert(p.runtime_id.clone(), guid);
            inputs.push(json!({"Source":{"Target":"Parameter","Id":p.runtime_id},"Weight":g.number::<f32>(input,"weight")?,"Type":kind(input)?,"Reflect":g.optional(input,"isReverse",false)?}));
        }
        for output in g.list(n, "outputs")? {
            let guid = g.guid(output, "destination")?;
            let p = document
                .parameter(&guid)
                .ok_or_else(|| invalid("Physics destination identity mismatch"))?;
            parameter_bindings.insert(p.runtime_id.clone(), guid);
            let axis = kind(output)?;
            let scale = if axis == "Angle" {
                g.number::<f32>(output, "angleScale")?
            } else {
                g.number::<f32>(
                    g.req(output, "translationScale")?,
                    if axis == "X" { "x" } else { "y" },
                )?
            };
            outputs.push(json!({"Destination":{"Target":"Parameter","Id":p.runtime_id},"VertexIndex":g.number::<usize>(output,"vertexIndex")?,"Scale":scale,"Weight":g.number::<f32>(output,"weight")?,"Type":axis,"Reflect":g.optional(output,"isReverse",false)?}));
        }
        let mut vertices = Vec::new();
        for v in g.list(n, "vertices")? {
            let p = g.req(v, "position")?;
            vertices.push(json!({"Position":{"X":g.number::<f32>(p,"x")?,"Y":g.number::<f32>(p,"y")?},"Mobility":g.number::<f32>(v,"mobility")?,"Delay":g.number::<f32>(v,"delay")?,"Acceleration":g.number::<f32>(v,"acceleration")?,"Radius":g.number::<f32>(v,"radius")?}));
        }
        let range = |name: &str| -> Result<Value> {
            Ok(
                json!({"Minimum":g.number::<f32>(n,&format!("normalized{name}ValueMin"))?,"Maximum":g.number::<f32>(n,&format!("normalized{name}ValueMax"))?,"Default":g.number::<f32>(n,&format!("normalized{name}DefaultValue"))?}),
            )
        };
        input_count += inputs.len();
        output_count += outputs.len();
        vertex_count += vertices.len();
        rigs.push(json!({"Id":runtime,"Input":inputs,"Output":outputs,"Vertices":vertices,"Normalization":{"Position":range("Position")?,"Angle":range("Angle")?}}));
    }
    let mut meta = json!({"PhysicsSettingCount":rigs.len(),"TotalInputCount":input_count,"TotalOutputCount":output_count,"VertexCount":vertex_count,"EffectiveForces":{"Gravity":{"X":0.,"Y":-1.},"Wind":{"X":0.,"Y":0.}},"PhysicsDictionary":dictionary});
    if let Some(fps) = g.field(set, "settingFPS")? {
        if fps.tag_name().name() != "null" {
            let value: f32 = super::graph::parse(fps.text().unwrap_or(""))?;
            meta["Fps"] = json!(value);
        }
    }
    let data: PhysicsDefinition =
        serde_json::from_value(json!({"Version":3,"Meta":meta,"PhysicsSettings":rigs}))
            .map_err(|e| invalid(e.to_string()))?;
    edit(
        document.replace_physics(Some(
            PhysicsAsset::from_wire(id(), data, |runtime| {
                parameter_bindings.get(runtime).cloned()
            })
            .map_err(|s| invalid(s.message))?,
        )),
    )
}
