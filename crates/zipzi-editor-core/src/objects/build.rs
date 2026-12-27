//! Build the immutable panel projection from the authoring document.
use super::bindings::{binding_axes, grid_points};
use super::{
    BindingInfo, ObjectIndex, ObjectInfo, ObjectKind as K, ObjectRef, Relation, RelationKind as R,
};
use std::sync::Arc;

use zipzi_core::document::{CdiParameterEntry, ExpressionTarget, ModelTargetRef, PosePartRef};
use zipzi_core::state::PhysicsTargetProjection;
use zipzi_core::{BindingAxis, state::DocumentState as Model};
use zipzi_sdk::dependencies::{self, DependencyDetail, ParameterInfluenceIndex};

impl ObjectIndex {
    pub fn add(&mut self, r: ObjectRef, name: impl Into<String>, enabled: Option<bool>) {
        let name = name.into();
        let structure = std::sync::Arc::make_mut(&mut self.structure);
        let slot = self.objects.push(ObjectInfo {
            name: if name.is_empty() { r.id.clone() } else { name },
            reference: r.clone(),
            diagnostic: None,
            enabled,
        });
        if matches!(
            r.kind,
            K::Part | K::Mesh | K::Deformer | K::Bone | K::Slot | K::Placeholder | K::ControlShape
        ) {
            structure.tree_slots.push(slot);
        }
        structure.slots.insert(r, slot);
    }
    pub(super) fn edge(
        &mut self,
        source: &ObjectRef,
        kind: R,
        target: ObjectRef,
        detail: impl Into<String>,
    ) {
        let i = self.relations.len();
        let structure = std::sync::Arc::make_mut(&mut self.structure);
        structure
            .outgoing
            .entry(source.clone())
            .or_default()
            .push(i);
        structure
            .incoming
            .entry(target.clone())
            .or_default()
            .push(i);
        self.relations.push(Relation {
            source: source.clone(),
            target,
            kind,
            detail: detail.into(),
        });
    }
    pub(super) fn ref_edge(&mut self, source: &ObjectRef, kind: R, target_kind: K, id: &str) {
        if !id.is_empty() {
            self.edge(source, kind, ObjectRef::new(target_kind, id), "");
        }
    }
    fn unresolved(&mut self, category: &str, runtime: &str) -> ObjectRef {
        let r = ObjectRef::new(K::Unresolved, format!("{category}:{runtime}"));
        if self.get(&r).is_none() {
            self.add(r.clone(), runtime, None);
            self.objects.last_mut().unwrap().diagnostic =
                Some("Unresolved reference; original ID retained".into());
        }
        r
    }
    fn add_binding(&mut self, info: BindingInfo) {
        self.add(
            info.reference.clone(),
            format!("{} · {}", info.target.id, info.layout()),
            None,
        );
        std::sync::Arc::make_mut(&mut self.structure)
            .binding_slots
            .insert(info.reference.clone(), self.bindings.len());
        self.bindings.push(info);
    }
    pub fn build(m: &Model) -> Self {
        Self::build_from_previous(m, None)
    }

    pub(crate) fn build_from_previous(m: &Model, previous: Option<&ObjectIndex>) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.object_index_build");
        let mut s = Self {
            draw_groups: zipzi_core::draw_order::resolved_groups(m).into(),
            ..Default::default()
        };
        let doc = ObjectRef::new(K::Document, m.id());
        s.add(doc.clone(), "Document", None);
        s.add_scene(m, &doc);
        s.add_parameters(m);
        s.add_bindings(m);
        s.add_motions(m);
        s.add_expressions(m);
        s.add_physics(m);
        s.add_pose(m);
        s.add_resources(m, &doc);
        let references = m.reference_projection();
        s.add_model_references(m, &doc, &references);
        s.refresh_scene_availability(m);
        let influences = s.add_dependencies(m);
        s.refresh_mask_relations(m);
        s.add_missing_references(m);
        s.build_influences(influences, previous);
        s.refresh_combined_parameter_rows(m, &references);
        s
    }

    fn add_scene(&mut self, m: &Model, doc: &ObjectRef) {
        if let Some(rig) = m.rig() {
            self.add_skeleton(rig);
            if let Some(id) = &rig.default_skin_id {
                self.edge(
                    doc,
                    R::ReferenceTarget,
                    ObjectRef::new(K::Skin, id),
                    "default skin",
                );
            }
            for id in &rig.setup_skins {
                self.edge(
                    doc,
                    R::ReferenceTarget,
                    ObjectRef::new(K::Skin, id),
                    "setup skin",
                );
            }
        }
        for group in self.draw_groups.clone().iter() {
            let role = ObjectRef::new(
                K::DrawOrderGroup,
                if group.owner.is_empty() {
                    m.id()
                } else {
                    &group.owner
                },
            );
            let name = if group.owner.is_empty() {
                "Drawing"
            } else {
                m.part(&group.owner)
                    .map_or(group.owner.as_str(), |p| p.name.as_str())
            };
            self.add(role.clone(), name, None);
        }
        for id in m.part_order() {
            if let Some(x) = m.part(id) {
                let r = ObjectRef::new(K::Part, id);
                self.add(r.clone(), &x.name, Some(x.enabled));
                self.ref_edge(&r, R::PartOwner, K::Part, &x.parent_id);
            }
        }
        for id in m.transform_order() {
            if let Some(x) = m.transform(id) {
                let r = ObjectRef::new(K::Deformer, id);
                self.add(r.clone(), &x.name, Some(x.enabled));
                self.ref_edge(&r, R::PartOwner, K::Part, x.part());
            }
        }
        for id in m.mesh_order() {
            if let Some(x) = m.mesh(id) {
                let r = ObjectRef::new(K::Mesh, id);
                self.add(r.clone(), &x.name, Some(x.enabled));
                self.ref_edge(&r, R::PartOwner, K::Part, &x.part_id);
                self.ref_edge(&r, R::Resource, K::Texture, &x.texture_asset_id);
            }
        }
        for id in m.offscreen_order() {
            if let Some(x) = m.offscreen(id) {
                let r = ObjectRef::new(K::Offscreen, id);
                self.add(r.clone(), &x.name, Some(x.enabled));
                self.ref_edge(&r, R::PartOwner, K::Part, &x.part_id);
            }
        }
    }

    fn add_parameters(&mut self, m: &Model) {
        for id in m.parameter_order() {
            if let Some(x) = m.parameter(id) {
                self.add(ObjectRef::new(K::Parameter, id), &x.name, None);
            }
        }
        for x in m.display_info().parameter_groups.iter().flatten() {
            let r = ObjectRef::new(K::ParameterGroup, &x.id);
            self.add(r.clone(), &x.name, None);
            if let Some(parent) = &x.parent_id {
                self.ref_edge(&r, R::ParameterGroup, K::ParameterGroup, parent);
            }
        }
        for x in m.display_info().parameters.iter().flatten() {
            let r = match x {
                CdiParameterEntry::Resolved { parameter_id, .. } => {
                    ObjectRef::new(K::Parameter, parameter_id)
                }
                CdiParameterEntry::Unresolved { runtime_id, .. } => {
                    self.unresolved("CDI parameter", runtime_id)
                }
            };
            if let Some(group) = x.group_id() {
                self.ref_edge(&r, R::ParameterGroup, K::ParameterGroup, group);
            }
        }
    }

    fn add_bindings(&mut self, m: &Model) {
        for child in m.binding_identities() {
            let kind = match child.kind {
                zipzi_core::document::BindingIdentityKind::Axis => K::BindingAxis,
                zipzi_core::document::BindingIdentityKind::Sample => K::BindingSample,
            };
            if kind == K::BindingAxis
                && let Some(axis) = binding_axes(m, &child.owner)
                    .and_then(|axes| axes.iter().find(|axis| axis.id == child.id))
                && !axis.parameter_id.is_empty()
            {
                self.edge(
                    &ObjectRef::new(K::Parameter, &axis.parameter_id),
                    R::ParameterAxis,
                    ObjectRef::new(kind, &child.id),
                    "axis driver",
                );
            }
            self.add(ObjectRef::new(kind, &child.id), &child.id, None);
            let owner_kind = if m.binding(&child.owner).is_some() {
                K::MeshBinding
            } else if m.scene_binding(&child.owner).is_some() {
                K::SceneBinding
            } else if m.glue(&child.owner).is_some() {
                K::Glue
            } else if m.blend_key_table(&child.owner).is_some() {
                K::BlendKeyTable
            } else {
                K::BlendConstraint
            };
            self.edge(
                &ObjectRef::new(kind, &child.id),
                R::EntryOf,
                ObjectRef::new(owner_kind, &child.owner),
                "binding-owned identity",
            );
        }
        for id in m.binding_order() {
            if let Some(x) = m.binding(id) {
                self.add_binding(BindingInfo {
                    reference: ObjectRef::new(K::MeshBinding, id),
                    target: ObjectRef::new(K::Mesh, &x.mesh_id),
                    axes: x.axes.clone().into(),
                    points: {
                        let layout = zipzi_core::function::GridLayout::new(&x.axes);
                        (0..layout.row_count().unwrap())
                            .map(|i| {
                                layout
                                    .coordinates(i)
                                    .unwrap()
                                    .map(|(_, s)| s.value)
                                    .collect()
                            })
                            .collect()
                    },
                    blend: false,
                });
            }
        }
        for id in m.scene_binding_order() {
            if let Some(x) = m.scene_binding(id) {
                self.add_binding(BindingInfo {
                    reference: ObjectRef::new(K::SceneBinding, id),
                    target: dependencies::scene_binding_target(x).into(),
                    axes: x.axes.clone().into(),
                    points: {
                        let layout = zipzi_core::function::GridLayout::new(&x.axes);
                        (0..layout.row_count().unwrap())
                            .map(|i| {
                                layout
                                    .coordinates(i)
                                    .unwrap()
                                    .map(|(_, s)| s.value)
                                    .collect()
                            })
                            .collect()
                    },
                    blend: false,
                });
            }
        }
        for id in m.glue_order() {
            if let Some(x) = m.glue(id) {
                let r = ObjectRef::new(K::Glue, id);
                self.add(r.clone(), &x.name, None);
                for (index, pair) in x.pairs.iter().enumerate() {
                    let child = ObjectRef::new(K::GlueVertexPair, &pair.id);
                    self.add(child.clone(), format!("Pair {}", index + 1), None);
                    self.edge(&r, R::Contains, child.clone(), "vertex pair");
                    if pair.vertex_a.is_none() || pair.vertex_b.is_none() {
                        self.objects.last_mut().unwrap().diagnostic =
                            Some("Choose both endpoint vertices".into());
                    }
                }
                if let Some(b) = &x.binding {
                    self.add_binding(BindingInfo {
                        reference: ObjectRef::new(K::GlueBinding, id),
                        target: r,
                        axes: b.axes.clone().into(),
                        points: grid_points(&b.axes).into(),
                        blend: false,
                    });
                }
            }
        }
        for id in m.blend_key_table_order() {
            if let Some(x) = m.blend_key_table(id) {
                let r = ObjectRef::new(K::BlendKeyTable, id);
                self.add(r.clone(), id, None);
                if !x.parameter_id.is_empty() {
                    self.edge(
                        &ObjectRef::new(K::Parameter, &x.parameter_id),
                        R::ParameterAxis,
                        r,
                        "shared driver",
                    );
                }
            }
        }
        for id in m.blend_constraint_order() {
            if let Some(x) = m.blend_constraint(id) {
                let r = ObjectRef::new(K::BlendConstraint, id);
                self.add(r.clone(), id, None);
                if !x.parameter_id.is_empty() {
                    self.edge(
                        &ObjectRef::new(K::Parameter, &x.parameter_id),
                        R::ParameterAxis,
                        r,
                        "shared driver",
                    );
                }
            }
        }
        for id in m.blend_binding_order() {
            if let Some(x) = m.blend_binding(id) {
                let r = ObjectRef::new(K::BlendBinding, id);
                let axes = m
                    .blend_key_table(&x.key_table_id)
                    .map(|t| {
                        vec![BindingAxis {
                            id: Default::default(),
                            samples: t.samples.clone(),
                            parameter_id: t.parameter_id.clone(),
                            keys: t.keys.clone(),
                        }]
                    })
                    .unwrap_or_default();
                let points = grid_points(&axes);
                self.add_binding(BindingInfo {
                    reference: r.clone(),
                    target: dependencies::blend_binding_target(x).into(),
                    axes: axes.into(),
                    points: points.into(),
                    blend: true,
                });
                self.ref_edge(&r, R::KeyTable, K::BlendKeyTable, &x.key_table_id);
                for c in &x.constraint_ids {
                    self.ref_edge(&r, R::Constraint, K::BlendConstraint, c);
                }
            }
        }
    }

    fn add_motions(&mut self, m: &Model) {
        for g in m.motion_groups() {
            let r = ObjectRef::new(K::MotionGroup, &g.id);
            self.add(r.clone(), &g.name, None);
            for e in &g.entries {
                self.edge(
                    &r,
                    R::Contains,
                    ObjectRef::new(K::MotionRegistration, &e.id),
                    "",
                );
            }
        }
        for e in m.motion_registrations() {
            let r = ObjectRef::new(K::MotionRegistration, &e.id);
            self.add(
                r.clone(),
                m.motion(&e.clip_id)
                    .map_or("Missing motion", |c| c.name.as_str()),
                None,
            );
        }
        for id in m.motion_order() {
            if let Some(x) = m.motion(id) {
                let r = ObjectRef::new(K::Motion, id);
                self.add(r.clone(), &x.name, None);
                let rows = Self::motion_rows(m, x);
                Arc::make_mut(&mut self.motions).push((id.clone(), Arc::new(rows)));
            }
        }
    }

    pub(super) fn motion_rows(m: &Model, x: &zipzi_core::document::MotionClipView) -> Self {
        let mut rows = Self::default();
        let id = &x.id;
        let clip_id: Arc<str> = Arc::from(id.as_str());
        let mut ordinals = super::motions::TrackOrdinals::default();
        for track in x.all_tracks() {
            let tr = ObjectRef::new(K::MotionTrack, track.id());
            Arc::make_mut(&mut rows.structure).motion_tracks.insert(
                rows.objects.len(),
                ordinals.location(clip_id.clone(), track),
            );
            rows.add(tr.clone(), format!("Track {}", track.id()), None);
            for key in track.keys() {
                let kr = ObjectRef::new(K::MotionKey, key.id);
                rows.add(kr.clone(), format!("Key {}", key.time), None);
                rows.edge(&tr, R::Contains, kr, "");
            }
        }

        for event in &x.events {
            let r = ObjectRef::new(K::MotionEvent, &event.id);
            rows.add(r.clone(), &event.value, None);
            rows.edge(&ObjectRef::new(K::Motion, id), R::Contains, r, "");
        }
        dependencies::visit_motion_track_dependencies(m, id, |edge, detail| {
            let label = match detail {
                DependencyDetail::Text(s) => s.to_owned(),
                DependencyDetail::ModelChannel(channel) => format!("Model channel {channel}"),
                DependencyDetail::Unresolved(..) => String::new(),
                DependencyDetail::Axis(_) => unreachable!("a motion is not a parameter binding"),
            };
            rows.edge(
                &edge.source.into(),
                edge.relation.into(),
                edge.target.into(),
                label,
            );
        });
        rows
    }

    fn add_expressions(&mut self, m: &Model) {
        for id in m.expression_order() {
            if let Some(x) = m.expression(id) {
                let r = ObjectRef::new(K::Expression, id);
                self.add(r.clone(), &x.name, None);
                for e in &x.entries {
                    let er = ObjectRef::new(K::ExpressionEntry, &e.id);
                    self.add(er.clone(), &e.id, None);
                    let diagnostic = match &e.target {
                        ExpressionTarget::Unspecified => {
                            Some("Parameter needs configuration".into())
                        }
                        ExpressionTarget::Unresolved { runtime_id } => {
                            Some(format!("Unresolved parameter: {runtime_id}"))
                        }
                        _ => None,
                    };
                    self.objects.last_mut().unwrap().diagnostic = diagnostic;
                    self.edge(&er, R::EntryOf, r.clone(), "");
                    let Some(target) = dependencies::expression_target(&e.target) else {
                        continue;
                    };
                    self.edge(
                        &r,
                        R::ExpressionWrites,
                        target.into(),
                        format!(
                            "{} · {:?}",
                            e.value,
                            e.blend
                                .unwrap_or(zipzi_core::document::ExpressionBlend::Add)
                        ),
                    );
                }
            }
        }
    }

    fn add_physics(&mut self, m: &Model) {
        if let Some(x) = m.physics() {
            let r = ObjectRef::new(K::Physics, &x.id);
            self.add(r.clone(), "Physics", None);
            for g in &x.data.settings {
                let gr = ObjectRef::new(K::PhysicsGroup, &g.id);
                let name = x
                    .data
                    .meta
                    .dictionary
                    .iter()
                    .find(|d| d.id == g.id)
                    .map_or(g.id.as_str(), |d| d.name.as_str());
                self.add(gr.clone(), name, None);
                self.edge(&r, R::Contains, gr.clone(), "");
                for input in &g.inputs {
                    let item = ObjectRef::new(K::PhysicsInput, &input.id);
                    self.add(item.clone(), format!("{:?} input", input.kind), None);
                    self.objects.last_mut().unwrap().diagnostic =
                        input.source.disabled_reason().map(|r| format!("{r:?}"));
                    self.edge(&gr, R::Contains, item.clone(), "");
                    let target = input
                        .source
                        .parameter_id()
                        .map(|id| ObjectRef::new(K::Parameter, id))
                        .unwrap_or_else(|| {
                            self.unresolved("physics input", &format!("{:?}", input.source))
                        });
                    let detail = format!(
                        "{:?} · weight {} · reflect {}; saved configuration",
                        input.kind, input.weight, input.reflect
                    );
                    self.edge(&gr, R::PhysicsInput, target.clone(), detail.clone());
                    self.edge(&item, R::PhysicsInput, target, detail);
                }
                for output in &g.outputs {
                    let item = ObjectRef::new(K::PhysicsOutput, &output.id);
                    self.add(item.clone(), format!("{:?} output", output.kind), None);
                    self.objects.last_mut().unwrap().diagnostic = output
                        .destination
                        .disabled_reason()
                        .map(|r| format!("{r:?}"));
                    self.edge(&gr, R::Contains, item.clone(), "");
                    let target = output
                        .destination
                        .parameter_id()
                        .map(|id| ObjectRef::new(K::Parameter, id))
                        .unwrap_or_else(|| {
                            self.unresolved("physics output", &format!("{:?}", output.destination))
                        });
                    let detail = format!(
                        "{:?} · node {} · weight {} · scale {}; saved configuration",
                        output.kind, output.node_id, output.weight, output.scale
                    );
                    self.edge(&gr, R::PhysicsOutput, target.clone(), detail.clone());
                    self.edge(&item, R::PhysicsOutput, target, detail);
                    self.edge(
                        &item,
                        R::PhysicsSample,
                        ObjectRef::new(K::PhysicsNode, &output.node_id),
                        "sample node",
                    );
                }
                for (i, node) in g.vertices.iter().enumerate() {
                    let item = ObjectRef::new(K::PhysicsNode, &node.id);
                    self.add(item.clone(), format!("Node {i}"), None);
                    self.edge(&gr, R::Contains, item, "");
                }
            }
        }
    }

    fn add_pose(&mut self, m: &Model) {
        if let Some(x) = m.pose() {
            let r = ObjectRef::new(K::Pose, &x.id);
            self.add(r.clone(), "Pose", None);
            for g in &x.groups {
                let gr = ObjectRef::new(K::PoseGroup, &g.id);
                self.add(gr.clone(), &g.name, None);
                self.edge(&r, R::Contains, gr.clone(), "");
                for (j, e) in g.entries.iter().enumerate() {
                    let er = ObjectRef::new(K::PoseEntry, &e.id);
                    self.add(er.clone(), format!("Member {}", j + 1), None);
                    self.edge(&gr, R::Contains, er.clone(), "");
                    if e.part != PosePartRef::Unspecified {
                        let target = self.pose_ref(&e.part);
                        self.edge(&er, R::PoseMember, target, "saved visibility switch");
                    } else {
                        self.objects.last_mut().unwrap().diagnostic =
                            Some("Choose a main Part".into());
                    }
                    for link in e.links.iter().flatten() {
                        let lr = ObjectRef::new(K::PoseLink, &link.id);
                        self.add(lr.clone(), "Link", None);
                        self.edge(&er, R::Contains, lr.clone(), "");
                        if link.target != PosePartRef::Unspecified {
                            let target = self.pose_ref(&link.target);
                            self.edge(&lr, R::PoseLink, target, "");
                        } else {
                            self.objects.last_mut().unwrap().diagnostic =
                                Some("Choose a linked Part".into());
                        }
                    }
                }
            }
        }
    }

    fn add_resources(&mut self, m: &Model, doc: &ObjectRef) {
        for id in m.asset_order() {
            if let Some(x) = m.asset(id) {
                self.add(ObjectRef::new(K::Texture, id), &x.name, None);
                self.objects.last_mut().unwrap().diagnostic = match &x.content {
                    zipzi_core::state::AssetContent::Image { .. } => None,
                    zipzi_core::state::AssetContent::Unresolved { source } => {
                        Some(format!("BrokenReference: image source {source}"))
                    }
                    zipzi_core::state::AssetContent::Empty => {
                        Some("NeedsConfiguration: image content".into())
                    }
                };
            }
        }
        for x in m.package_attachments() {
            self.add(ObjectRef::new(K::Attachment, &x.id), &x.path, None);
            if x.bytes.is_none() {
                self.objects.last_mut().unwrap().diagnostic =
                    Some("NeedsConfiguration: attachment content".into());
            }
        }
        for (kind, path) in m.model3_settings().runtime_attachment_refs() {
            let target = match path {
                zipzi_core::document::AttachmentRef::Resolved { attachment_id } => {
                    ObjectRef::new(K::Attachment, attachment_id)
                }
                zipzi_core::document::AttachmentRef::Unresolved { path } => {
                    self.unresolved(kind, path)
                }
            };
            self.edge(doc, R::Resource, target, "");
        }
    }

    fn add_model_references(
        &mut self,
        m: &Model,
        doc: &ObjectRef,
        references: &zipzi_core::document::ReferenceProjection,
    ) {
        for area in m.model3_settings().hit_areas.iter().flatten() {
            let r = ObjectRef::new(K::ModelHitArea, &area.id);
            self.add(r.clone(), &area.name, None);
            self.edge(doc, R::Contains, r.clone(), "HitArea");
        }
        for group in m.model3_settings().groups.iter().flatten() {
            let r = ObjectRef::new(K::ModelParameterGroup, &group.id);
            self.add(r.clone(), &group.name, None);
            self.edge(doc, R::Contains, r.clone(), "behavior group");
            for (i, member) in group.parameters.iter().enumerate() {
                let child = ObjectRef::new(K::ModelParameterMember, &member.id);
                self.add(child.clone(), format!("Member {}", i + 1), None);
                self.edge(&r, R::Contains, child.clone(), "member");
                let target = match &member.target {
                    ModelTargetRef::Resolved { object_id } => {
                        Some(ObjectRef::new(K::Parameter, object_id))
                    }
                    ModelTargetRef::Unresolved { runtime_id } => {
                        Some(self.unresolved("model parameter group", runtime_id))
                    }
                    ModelTargetRef::Unspecified => None,
                };
                if let Some(target) = target {
                    self.edge(&child, R::ReferenceTarget, target, "");
                }
            }
        }
        for disabled in &references.disabled {
            if let Some(identity) = m.reference_identity(&disabled.id) {
                let kind = match identity.kind {
                    zipzi_core::document::ReferenceKind::ModelParameterGroup => {
                        K::ModelParameterGroup
                    }
                    zipzi_core::document::ReferenceKind::ModelParameterMember => {
                        K::ModelParameterMember
                    }
                    zipzi_core::document::ReferenceKind::ModelHitArea => K::ModelHitArea,
                    zipzi_core::document::ReferenceKind::CdiCombinedSet
                    | zipzi_core::document::ReferenceKind::CdiCombinedMember => continue,
                };
                if let Some(&slot) = self
                    .structure
                    .slots
                    .get(&ObjectRef::new(kind, &disabled.id))
                {
                    self.objects[slot].diagnostic =
                        Some(format!("NeedsConfiguration: {:?}", disabled.reason));
                }
            }
        }
    }

    fn add_dependencies(&mut self, m: &Model) -> ParameterInfluenceIndex {
        let mut influences = ParameterInfluenceIndex::default();
        dependencies::visit_authoring_dependencies(m, &self.draw_groups.clone(), |edge, detail| {
            if edge.relation == dependencies::DependencyRelation::Mask {
                return;
            }
            influences.insert(m, &edge);
            let source = ObjectRef::from(edge.source);
            let target = ObjectRef::from(edge.target);
            let label = match detail {
                DependencyDetail::Text(text) => text.to_owned(),
                DependencyDetail::ModelChannel(channel) => format!("Model channel {channel}"),
                DependencyDetail::Axis(keys) => {
                    let p = std::sync::Arc::make_mut(&mut self.structure)
                        .parameters
                        .entry(source.id.clone())
                        .or_default();
                    if target.kind == K::BlendBinding {
                        p.blend.push(target.clone());
                    } else {
                        p.regular.push(target.clone());
                    }
                    format!("{keys} keys")
                }
                DependencyDetail::Unresolved(category, id) => {
                    self.unresolved(category, id);
                    String::new()
                }
            };
            // Motion rows own these edges. Unresolved target diagnostics above
            // remain shared with all other document references.
            if source.kind != K::MotionTrack && target.kind != K::MotionTrack {
                self.edge(&source, edge.relation.into(), target, label);
            }
        });
        influences
    }

    fn add_missing_references(&mut self, m: &Model) {
        // Missing endpoints stay navigable diagnostic objects, distinct from unused objects.
        let missing: Vec<_> = self
            .relations()
            .flat_map(|e| [&e.source, &e.target])
            .filter(|r| self.get(r).is_none())
            .cloned()
            .collect();
        for r in missing {
            if self.get(&r).is_none() {
                self.add(r.clone(), &r.id, None);
                self.objects.last_mut().unwrap().diagnostic = Some("Missing reference".into());
            }
        }
        for path in m.missing_attachments() {
            let r = ObjectRef::new(K::Attachment, path);
            if self.get(&r).is_none() {
                self.add(r, path, None);
                self.objects.last_mut().unwrap().diagnostic = Some("Missing attachment".into());
            }
        }
    }

    pub(crate) fn refresh_combined_parameter_rows(
        &mut self,
        model: &Model,
        projection: &zipzi_core::document::ReferenceProjection,
    ) {
        use zipzi_core::document::CdiParameterRef;

        let mut rows = Self::default();
        let document = ObjectRef::new(K::Document, model.id());
        for set in model.display_info().combined_parameters.iter().flatten() {
            let owner = ObjectRef::new(K::CdiCombinedSet, &set.id);
            rows.add(owner.clone(), "Combined parameters", None);
            rows.edge(&document, R::Contains, owner.clone(), "combined set");
            for (i, member) in set.members.iter().enumerate() {
                let child = ObjectRef::new(K::CdiCombinedMember, &member.id);
                rows.add(child.clone(), format!("Member {}", i + 1), None);
                rows.edge(&owner, R::Contains, child.clone(), "member");
                let target = match &member.target {
                    CdiParameterRef::Resolved { parameter_id } => {
                        ObjectRef::new(K::Parameter, parameter_id)
                    }
                    CdiParameterRef::Unresolved { runtime_id } => {
                        rows.unresolved("combined set", runtime_id)
                    }
                    CdiParameterRef::Unspecified => continue,
                };
                rows.edge(&child, R::ReferenceTarget, target, "");
            }
        }
        for disabled in &projection.disabled {
            let kind = if disabled.owner.is_some() {
                K::CdiCombinedMember
            } else {
                K::CdiCombinedSet
            };
            if let Some(&slot) = rows
                .structure
                .slots
                .get(&ObjectRef::new(kind, &disabled.id))
            {
                rows.objects[slot].diagnostic =
                    Some(format!("NeedsConfiguration: {:?}", disabled.reason));
            }
        }

        self.objects.set_sections(std::iter::empty());
        if let Some(previous) = self.combined_parameters.take() {
            self.objects.truncate(previous.object_start);
            self.relations.truncate(previous.relation_start);
        }
        if rows.objects.is_empty() {
            self.attach_motion_rows();
            return;
        }
        self.combined_parameters = Some(super::CombinedParameterRows {
            object_start: self.objects.len(),
            relation_start: self.relations.len(),
            structure: rows.structure,
        });
        for row in &rows.objects {
            self.objects.push(row.clone());
        }
        for edge in &rows.relations {
            self.relations.push(edge.clone());
        }
        self.attach_motion_rows();
    }

    pub(super) fn attach_motion_rows(&mut self) {
        self.objects
            .set_sections(self.motions.iter().map(|(_, rows)| rows.objects.clone()));
    }

    fn pose_ref(&mut self, p: &PosePartRef) -> ObjectRef {
        match p {
            PosePartRef::Unspecified => unreachable!("unconfigured references have no edge"),
            PosePartRef::Resolved { part_id } => ObjectRef::new(K::Part, part_id),
            PosePartRef::Unresolved { runtime_id } => self.unresolved("pose Part", runtime_id),
        }
    }
}
