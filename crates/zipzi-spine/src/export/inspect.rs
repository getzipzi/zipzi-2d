use super::*;
use std::collections::BTreeSet;
pub(super) fn collect(
    doc: &DocumentState,
    bake: bool,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<Vec<SpineIssue>, Status> {
    let mut issues = Vec::new();
    let clip_owner = std::cell::Cell::new(None::<&str>);
    let mut add = |id: &str, code, reason: String, suggestion| {
        issues.push(SpineIssue {
            code,
            stage: match code {
                "SPINE_MISSING_IMAGE" => "resources",
                "SPINE_SLOT_BLEND"
                | "SPINE_DEFAULT_PLACEHOLDER_COLLISION"
                | "SPINE_SETUP_SKINS" => "slot_skin",
                "SPINE_BONE_CHANNEL" | "SPINE_WARP_CHANNEL" => "animation",
                _ => "scene",
            },
            clip_id: clip_owner.get().map(str::to_owned),
            details: Default::default(),
            object_id: id.to_owned(),
            message: reason,
            suggestion,
        })
    };
    let flatten = "Bake the sampled outputs into direct tracks or save a native project.";
    if let Err(error) = doc.check_flat_export(Some(zipzi_core::function::CHARACTER_INSTANCE)) {
        add(
            doc.id(),
            "FUNCTION_EXPORT_UNSUPPORTED",
            error.message,
            flatten,
        );
    }
    let author = "Use bones, slot attachments or mesh deform keys for this behavior.";
    let bake_pose = "Enable final-pose baking or save a native project.";
    for bone in doc.rig().into_iter().flat_map(|rig| &rig.bones) {
        if let Some(zipzi_core::SpaceParentId::Warp(id)) = &bone.parent_id {
            add(
                &bone.id,
                "SPINE_BONE_WARP_PARENT",
                format!("Bone '{}' has Warp parent '{id}'", bone.name),
                author,
            );
        }
        if bone.inherit == Inherit::Direction {
            add(
                &bone.id,
                "SPINE_BONE_INHERIT",
                format!("Bone '{}' uses direction inheritance", bone.name),
                author,
            );
        }
        if bone.setup.appearance != Default::default() || !bone.enabled || bone.part_visibility {
            add(
                &bone.id,
                "SPINE_BONE_APPEARANCE",
                format!(
                    "Bone '{}' drives inherited appearance or visibility",
                    bone.name
                ),
                author,
            );
        }
        if bone.motion_space.is_some() {
            add(
                &bone.id,
                "SPINE_MOTION_SPACE",
                format!("Bone '{}' uses a separate skinning parent", bone.name),
                bake_pose,
            );
        }
        if let Some(anchor) = &bone.surface_anchor {
            add(
                &bone.id,
                "SPINE_SURFACE_ANCHOR",
                format!(
                    "Bone '{}' follows surface {}",
                    bone.name,
                    anchor.source.as_str()
                ),
                bake_pose,
            );
        }
    }
    let rename = "Give each object in this namespace a unique, nonempty name.";
    // Visit each path once, including Warp ancestors hidden behind a Bone.
    // Every Bone is exported, even if it has no attached Mesh.
    let mut dependencies = HashSet::<&str>::new();
    let anchors = doc
        .rig()
        .into_iter()
        .flat_map(|rig| &rig.bones)
        .filter_map(|b| b.surface_anchor.as_ref().map(|a| a.source.as_str()));
    for id in doc
        .bone_order()
        .iter()
        .chain(doc.mesh_order())
        .map(String::as_str)
        .chain(anchors)
    {
        let mut cursor = Some(id);
        while let Some(current) = cursor {
            check()?;
            if current.is_empty() || !dependencies.insert(current) {
                break;
            }
            cursor = doc.scene_deformer_parent(current);
        }
    }
    for id in doc.mesh_order() {
        check()?;
        let mesh = doc.mesh(id).unwrap();
        let mut parent = mesh.part_id.as_str();
        while let Some(p) = doc.part(parent) {
            if !dependencies.insert(&p.id) {
                break;
            }
            parent = &p.parent_id;
        }
    }
    let mut consumers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for id in doc.glue_order() {
        check()?;
        let g = doc.glue(id).unwrap();
        for axis in g.binding.iter().flat_map(|b| &b.axes) {
            consumers.entry(&axis.parameter_id).or_default().insert(id);
        }
        add(
            id,
            "SPINE_GLUE",
            format!(
                "Glue '{}' joins {} and {}",
                g.name,
                g.mesh_a_id.as_str(),
                g.mesh_b_id.as_str()
            ),
            author,
        );
    }
    for id in doc.offscreen_order() {
        check()?;
        let o = doc.offscreen(id).unwrap();
        if dependencies.contains(o.part_id.as_str()) {
            add(
                id,
                "SPINE_OFFSCREEN",
                format!("Offscreen '{}' composites part {}", o.name, o.part_id),
                author,
            );
        }
    }
    for id in doc.binding_order() {
        check()?;
        let b = doc.binding(id).unwrap();
        for axis in &b.axes {
            consumers.entry(&axis.parameter_id).or_default().insert(id);
        }
        add(
            id,
            "SPINE_MESH_KEYFORMS",
            format!("Parameter keyforms drive mesh {}", b.mesh_id),
            author,
        );
    }
    for id in doc.blend_binding_order() {
        check()?;
        let b = doc.blend_binding(id).unwrap();
        if dependencies.contains(b.target_id.as_str()) {
            if let Some(table) = doc.blend_key_table(&b.key_table_id) {
                consumers.entry(&table.parameter_id).or_default().insert(id);
            }
            add(
                id,
                "SPINE_BLEND_SHAPE",
                format!("BlendShape drives {}", b.target_id),
                author,
            );
        }
    }
    for id in doc.scene_binding_order() {
        check()?;
        let b = doc.scene_binding(id).unwrap();
        if dependencies.contains(b.track.target_id()) {
            for axis in &b.axes {
                consumers.entry(&axis.parameter_id).or_default().insert(id);
            }
            let parameters: Vec<_> = b.axes.iter().map(|axis| &axis.parameter_id).collect();
            add(
                id,
                "SPINE_PARAMETER_BINDING",
                format!("Parameters {parameters:?} drive {}", b.track.target_id()),
                author,
            );
        }
    }
    for id in doc.expression_order() {
        check()?;
        if let Err(error) = doc.check_expression_export(id) {
            add(id, "FUNCTION_EXPORT_UNSUPPORTED", error.message, flatten);
        }
        for entry in &doc.expression(id).unwrap().entries {
            if let zipzi_core::document::ExpressionTarget::Resolved { parameter_id } = &entry.target
            {
                if let Some(targets) = consumers.get(parameter_id.as_str()) {
                    add(
                        &entry.id,
                        "SPINE_EXPRESSION_DRIVER",
                        format!("Expression {id} drives {parameter_id} → {targets:?}"),
                        author,
                    );
                }
            }
        }
    }
    if let Some(physics) = doc.physics() {
        if let Err(error) = doc.check_physics_export() {
            add(
                &physics.id,
                "FUNCTION_EXPORT_UNSUPPORTED",
                error.message,
                flatten,
            );
        }
        for rig in physics.data.enabled_settings() {
            for output in &rig.outputs {
                if let Some((parameter, targets)) = output
                    .destination
                    .parameter_id()
                    .and_then(|p| consumers.get(p).map(|t| (p, t)))
                {
                    add(
                        &output.id,
                        "SPINE_PHYSICS_DRIVER",
                        format!("Physics {} drives {parameter} → {targets:?}", rig.id),
                        author,
                    );
                }
            }
        }
    }
    for id in doc.mesh_order() {
        check()?;
        let m = doc.mesh(id).unwrap();
        if let Some(t) = doc.transform(m.parent()) {
            add(
                id,
                "SPINE_DEFORMER_PARENT",
                format!(
                    "Mesh '{}' depends on Warp deformer '{}' ({})",
                    m.name, t.name, t.id
                ),
                author,
            );
        } else if m.skinning.is_some() {
            if let Some(parent) = doc.bone(m.parent()) {
                add(
                    id,
                    "SPINE_POST_SKIN_BONE",
                    format!(
                        "Mesh '{}' applies Bone '{}' ({}) after skinning. Spine cannot apply this second transform",
                        m.name, parent.name, parent.id
                    ),
                    bake_pose,
                );
            }
        }
        if !m.double_sided {
            add(
                id,
                "SPINE_BACKFACE_CULLING",
                "Spine cannot preserve per-mesh backface culling".into(),
                "Enable double-sided drawing on this mesh.",
            );
        }
        if !m.masks.is_empty()
            || m.inverted_mask
            || blend(m).is_none()
            || m.appearance.screen != [0.; 3]
        {
            add(
                id,
                "SPINE_APPEARANCE",
                "Mask, screen color or extended blend mode".into(),
                author,
            );
        }
        if !m
            .texture_asset_id
            .resolved_id()
            .is_some_and(|id| doc.has_image_content(id))
        {
            add(
                id,
                "SPINE_MISSING_IMAGE",
                "Missing texture image".into(),
                "Assign a resolved image to this mesh.",
            );
        }
        if m.sequence.is_some() {
            add(
                id,
                "SPINE_ATTACHMENT_SEQUENCE",
                "Attachment uses a sequence of images".into(),
                "Use independent attachments with editable timelines.",
            );
        }
        if let Some((s, _)) = doc.slot_member(id) {
            if m.skinning.is_none() && m.parent() != s.bone_id {
                add(
                    id,
                    "SPINE_RIGID_SLOT_PARENT",
                    format!(
                        "Rigid geometry parent '{}' differs from slot bone {}",
                        m.parent(),
                        s.bone_id
                    ),
                    "Place the rigid mesh on the same bone as its slot.",
                );
            }
        }
        if let Some(part) = doc.part(&m.part_id) {
            let mut p = Some(part);
            while let Some(part) = p {
                if !part.enabled {
                    add(
                        id,
                        "SPINE_DISABLED_PART",
                        format!("Disabled parent part {}", part.id),
                        "Enable the part or set static opacity on its meshes.",
                    );
                    break;
                }
                p = doc.part(&part.parent_id);
            }
        }
    }
    let mut names = HashMap::new();
    for id in doc.slot_order() {
        check()?;
        let s = doc.slot(id).unwrap();
        if let Some(other) = names.insert(s.name.clone(), id) {
            add(
                id,
                "SPINE_NAME_COLLISION",
                format!("Duplicate slot name with {other}"),
                rename,
            );
        }
        let mut modes = s
            .members
            .iter()
            .filter_map(|m| doc.mesh(m.target_id()))
            .filter_map(blend);
        if let Some(mode) = modes.next() {
            if modes.any(|m| mode != m) {
                add(
                    id,
                    "SPINE_SLOT_BLEND",
                    "Slot members require different blend modes".into(),
                    "Use a shared blend mode or separate slots.",
                );
            }
        }
        if s.legacy_attachment_ties && s.members.len() > 1 {
            add(
                id,
                "SPINE_SLOT_ORDER_TIE",
                "Attachment selection can change draw order ties".into(),
                "Give the slot a distinct drawing priority.",
            );
        }
    }
    for id in doc
        .mesh_order()
        .iter()
        .filter(|id| doc.slot_member(id).is_none())
    {
        check()?;
        let m = doc.mesh(id).unwrap();
        let name = if m.name.is_empty() {
            format!("mesh-{id}")
        } else {
            m.name.clone()
        };
        if let Some(other) = names.insert(name, id) {
            add(
                id,
                "SPINE_NAME_COLLISION",
                format!("Duplicate generated slot name with {other}"),
                rename,
            );
        }
    }
    if let Some(rig) = doc.rig() {
        if rig
            .setup_skins
            .iter()
            .any(|s| Some(s) != rig.default_skin_id.as_ref())
        {
            add(
                doc.id(),
                "SPINE_SETUP_SKINS",
                "Setup skin stack changes default fallback".into(),
                "Choose the default skin as the only setup skin.",
            );
        }
        let default_entries: HashMap<_, _> = rig
            .default_skin_id
            .as_deref()
            .and_then(|id| doc.skin(id))
            .into_iter()
            .flat_map(|s| &s.entries)
            .map(|e| ((&e.slot_id, &e.placeholder_id), &e.target_id))
            .collect();
        for skin in rig
            .skins
            .iter()
            .filter(|s| Some(&s.id) != rig.default_skin_id.as_ref())
        {
            for entry in &skin.entries {
                if let Some(other) = default_entries.get(&(&entry.slot_id, &entry.placeholder_id)) {
                    add(&entry.target_id,"SPINE_DEFAULT_PLACEHOLDER_COLLISION",
                        format!("Slot {} uses placeholder {} for default attachment {other} and skin '{}' attachment {}",entry.slot_id,entry.placeholder_id,skin.name,entry.target_id),
                        "Use separate placeholders for the default attachment and named skins, or put both variants in named skins.");
                }
            }
        }
        for skin in &rig.skins {
            if skin.name == "default" && rig.default_skin_id.as_ref() != Some(&skin.id) {
                add(
                    &skin.id,
                    "SPINE_NAME_COLLISION",
                    "Named skin collides with the default skin".into(),
                    rename,
                );
            }
        }
    }
    for id in doc.motion_order() {
        check()?;
        clip_owner.set(Some(id));
        if let Err(error) = doc.check_track_export(Some(id), bake) {
            add(id, "FUNCTION_EXPORT_UNSUPPORTED", error.message, flatten);
        }
        let clip = doc.motion(id).unwrap();
        if let Some(skeletal) = &clip.skeletal {
            for (target, track) in &skeletal.channels.warps {
                add(
                    &track.id,
                    "SPINE_WARP_CHANNEL",
                    format!(
                        "Motion '{}' ({id}) animates Warp points on {target}",
                        clip.name
                    ),
                    bake_pose,
                );
            }
            for t in &skeletal.channels.scalars {
                if let Channel::Bone(ch) = t.channel {
                    if animation::bone_timeline(ch).is_none() {
                        add(
                            &t.id,
                            "SPINE_BONE_CHANNEL",
                            format!(
                                "Motion '{}' ({id}) animates Bone {} property {}",
                                clip.name,
                                t.target,
                                ch.port()
                            ),
                            bake_pose,
                        );
                    }
                }
            }
        }
        for event in &clip.events {
            if event
                .skeletal
                .as_ref()
                .is_some_and(|e| e.legacy_direct_only || e.legacy_order.is_some())
            {
                add(
                    &event.id,
                    "SPINE_LEGACY_EVENT",
                    format!("Motion {id} uses legacy event delivery order"),
                    "Use the motion timeline event ordering.",
                );
            }
        }
        for t in &clip.tracks {
            add(
                &t.id,
                "SPINE_MOTION_CURVE",
                format!(
                    "Motion '{}' ({id}) has a Cubism curve {:?}",
                    clip.name, t.target
                ),
                author,
            );
        }
    }
    clip_owner.set(None);
    if let Some(p) = doc.pose() {
        use zipzi_core::document::PosePartRef;
        for entry in p.groups.iter().flat_map(|g| &g.entries) {
            for target in std::iter::once(&entry.part).chain(
                entry
                    .links
                    .iter()
                    .flat_map(|links| links.iter().map(|l| &l.target)),
            ) {
                if let PosePartRef::Resolved { part_id } = target {
                    if dependencies.contains(part_id.as_str()) {
                        add(
                            &entry.id,
                            "SPINE_PART_POSE",
                            format!("Pose {} controls exported part {part_id}", p.id),
                            author,
                        );
                    }
                }
            }
        }
    }
    let mut check_names = |objects: Vec<(&str, &str)>, kind: &str| {
        let mut names = HashMap::new();
        for (id, name) in objects {
            if name.trim().is_empty() {
                add(id, "SPINE_EMPTY_NAME", format!("Unnamed {kind}"), rename);
            }
            if let Some(other) = names.insert(name, id) {
                add(
                    id,
                    "SPINE_NAME_COLLISION",
                    format!("{kind} '{name}' shares its name with {other}"),
                    rename,
                );
            }
        }
    };
    if let Some(rig) = doc.rig() {
        check_names(
            rig.bones
                .iter()
                .map(|b| (b.id.as_str(), b.name.as_str()))
                .collect(),
            "Bone",
        );
        check_names(
            rig.skins
                .iter()
                .map(|b| (b.id.as_str(), b.name.as_str()))
                .collect(),
            "Skin",
        );
        for s in &rig.slots {
            check_names(
                s.placeholders
                    .iter()
                    .map(|p| (p.id.as_str(), p.name.as_str()))
                    .collect(),
                "Slot placeholder",
            );
        }
        for kind in ["ik", "transform", "path", "physics"] {
            check_names(
                rig.constraints
                    .iter()
                    .filter(|c| constraints::kind(&c.kind) == kind)
                    .map(|c| (c.id.as_str(), c.name.as_str()))
                    .collect(),
                kind,
            );
        }
    }
    check_names(
        doc.motion_order()
            .iter()
            .map(|id| (id.as_str(), doc.motion(id).unwrap().name.as_str()))
            .collect(),
        "Motion",
    );
    Ok(issues)
}
