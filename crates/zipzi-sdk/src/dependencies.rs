//! Authoring dependencies. Edges carry stable identities; display names do not participate.
use std::collections::{BTreeSet, HashMap, HashSet};
use zipzi_contract::authoring::ObjectKind as K;
use zipzi_core::{
    document::{AttachmentRef, ExpressionTarget, MotionTrackTarget, MotionTrackView},
    state::DocumentState,
    BlendShapeTargetKind, SceneTrack, SpaceParentId, Status,
};

pub use zipzi_contract::authoring::reports::{
    DependencyEdge, DependencyNode, DependencyRelation, DependencyRole, DependencySpecial,
};
use DependencyRelation as R;
fn node(k: K, id: &str) -> DependencyNode {
    DependencyNode::object(k, id)
}
#[derive(Default)]
struct Graph {
    edges: Vec<DependencyEdge>,
}
impl Graph {
    fn edge(&mut self, source: DependencyNode, relation: R, target: DependencyNode) {
        if !target.id.is_empty() {
            self.edges.push(DependencyEdge {
                source,
                relation,
                target,
            });
        }
    }
    fn space(&mut self, source: DependencyNode, parent: &Option<SpaceParentId>) {
        if let Some(parent) = parent {
            self.edge(
                source,
                R::DeformParent,
                node(
                    match parent {
                        SpaceParentId::Bone(_) => K::Bone,
                        SpaceParentId::Transform(_) => K::Transform,
                    },
                    parent.as_str(),
                ),
            );
        }
    }
    fn geometry(&mut self, doc: &DocumentState) {
        for id in doc.transform_order() {
            self.space(
                node(K::Transform, id),
                &doc.transform(id).unwrap().parent_id,
            );
        }
        for id in doc.mesh_order() {
            let m = doc.mesh(id).unwrap();
            self.space(node(K::Mesh, id), &m.parent_id);
            if let Some(skin) = &m.skinning {
                for (bone, active) in skin.referenced_bones() {
                    self.edge(
                        node(K::Mesh, id),
                        if active { R::Skinning } else { R::Reference },
                        node(K::Bone, bone),
                    );
                }
            }
        }
        for id in doc.bone_order() {
            if let Some(parent) = &doc.bone_record(id).unwrap().bone.parent_id {
                self.edge(node(K::Bone, id), R::DeformParent, node(K::Bone, parent));
            }
        }
        for id in doc.glue_order() {
            let g = doc.glue(id).unwrap();
            self.edge(node(K::Glue, id), R::GlueA, node(K::Mesh, &g.mesh_a_id));
            self.edge(node(K::Glue, id), R::GlueB, node(K::Mesh, &g.mesh_b_id));
        }
    }
    fn drawing_references(&mut self, doc: &DocumentState) {
        for group in zipzi_core::draw_order::resolved_groups(doc) {
            let owner = if group.owner.is_empty() {
                doc.id()
            } else {
                &group.owner
            };
            for item in &group.items {
                let kind = if doc.mesh(item).is_some() {
                    K::Mesh
                } else {
                    K::Part
                };
                self.edge(
                    node(K::DrawOrderGroup, owner),
                    R::DrawMember,
                    node(kind, item),
                );
            }
        }
        for (object, masks) in doc
            .mesh_order()
            .iter()
            .map(|id| (node(K::Mesh, id), &doc.mesh(id).unwrap().masks))
            .chain(
                doc.offscreen_order()
                    .iter()
                    .map(|id| (node(K::Offscreen, id), &doc.offscreen(id).unwrap().masks)),
            )
        {
            for mask in masks {
                self.edge(object.clone(), R::Mask, node(K::Mesh, mask));
            }
        }
        for area in doc.model3_settings().hit_areas.iter().flatten() {
            if let zipzi_contract::document::ModelTargetRef::Resolved { object_id } = &area.mesh {
                self.edge(
                    node(K::ModelHitArea, &area.id),
                    R::HitArea,
                    node(K::Mesh, object_id),
                );
            }
        }
    }
    fn bindings(&mut self, doc: &DocumentState) {
        let mut binding =
            |b: DependencyNode, target: DependencyNode, axes: &[zipzi_core::BindingAxis]| {
                for a in axes.iter().filter(|a| !a.parameter_id.is_empty()) {
                    self.edge(
                        node(K::Parameter, &a.parameter_id),
                        R::ParameterAxis,
                        b.clone(),
                    );
                }
                self.edge(b, R::BindingTarget, target);
            };
        for id in doc.binding_order() {
            let b = doc.binding(id).unwrap();
            binding(node(K::MeshBinding, id), node(K::Mesh, &b.mesh_id), &b.axes);
        }
        for id in doc.scene_binding_order() {
            let b = doc.scene_binding(id).unwrap();
            let kind = match b.track {
                SceneTrack::Part { .. } => K::Part,
                SceneTrack::Bone { .. } => K::Bone,
                _ => K::Transform,
            };
            binding(
                node(K::SceneBinding, id),
                node(kind, b.target_id()),
                &b.axes,
            );
        }
        for id in doc.glue_order() {
            if let Some(b) = &doc.glue(id).unwrap().binding {
                binding(
                    DependencyNode::special(DependencySpecial::GlueBinding, id),
                    node(K::Glue, id),
                    &b.axes,
                );
            }
        }
        for id in doc.blend_binding_order() {
            let b = doc.blend_binding(id).unwrap();
            let k = match b.target_kind {
                BlendShapeTargetKind::Mesh => K::Mesh,
                BlendShapeTargetKind::Warp | BlendShapeTargetKind::Rotation => K::Transform,
                BlendShapeTargetKind::Part => K::Part,
                BlendShapeTargetKind::Glue => K::Glue,
                BlendShapeTargetKind::Offscreen => K::Offscreen,
            };
            if let Some(table) = doc
                .blend_key_table(&b.key_table_id)
                .filter(|t| !t.parameter_id.is_empty())
            {
                self.edge(
                    node(K::Parameter, &table.parameter_id),
                    R::ParameterAxis,
                    node(K::BlendBinding, id),
                );
            }
            self.edge(
                node(K::BlendBinding, id),
                R::BlendTarget,
                node(k, &b.target_id),
            );
        }
    }
    fn animation(&mut self, d: &DocumentState) {
        for entry in d.motion_registrations() {
            self.edge(
                node(K::MotionRegistration, &entry.id),
                R::Resource,
                node(K::Motion, &entry.clip_id),
            );
            if let Some(sound) = &entry.sound {
                self.edge(
                    node(K::MotionRegistration, &entry.id),
                    R::Resource,
                    match sound {
                        AttachmentRef::Resolved { attachment_id } => {
                            node(K::Attachment, attachment_id)
                        }
                        AttachmentRef::Unresolved { path } => {
                            DependencyNode::unresolved("sound", path)
                        }
                    },
                );
            }
        }
        for id in d.motion_order() {
            for t in d.motion(id).unwrap().all_tracks() {
                let track = node(K::MotionTrack, t.id());
                self.edge(node(K::Motion, id), R::Contains, track.clone());
                if let MotionTrackView::Curve(c) = t {
                    let target = match &c.target {
                        MotionTrackTarget::Parameter { parameter_id } => {
                            node(K::Parameter, parameter_id)
                        }
                        MotionTrackTarget::PartOpacity { part_id } => node(K::Part, part_id),
                        MotionTrackTarget::Model { .. } => {
                            DependencyNode::special(DependencySpecial::Document, d.id())
                        }
                        MotionTrackTarget::Unresolved {
                            category,
                            runtime_id,
                        } => DependencyNode::unresolved(category, runtime_id),
                        MotionTrackTarget::Unspecified => {
                            DependencyNode::unresolved("NeedsConfiguration", t.id())
                        }
                    };
                    self.edge(track, R::MotionWrites, target);
                } else {
                    if let MotionTrackView::Attachment(a) = t {
                        for p in a.selected_placeholders() {
                            self.edge(
                                track.clone(),
                                R::Reference,
                                DependencyNode::special(DependencySpecial::Placeholder, p),
                            );
                        }
                    }
                    t.visit_skeletal_targets(
                        |id| d.mesh(id).is_some(),
                        |n| self.edge(track.clone(), R::MotionWrites, n.into()),
                    );
                }
            }
        }
        for id in d.expression_order() {
            for e in &d.expression(id).unwrap().entries {
                let target = match &e.target {
                    ExpressionTarget::Resolved { parameter_id } => node(K::Parameter, parameter_id),
                    ExpressionTarget::Unresolved { runtime_id } => {
                        DependencyNode::unresolved("expression parameter", runtime_id)
                    }
                    ExpressionTarget::Unspecified => continue,
                };
                self.edge(node(K::ExpressionEntry, &e.id), R::ExpressionWrites, target);
            }
        }
    }
}

pub use zipzi_contract::authoring::reports::BoneDependencyReport;
pub fn bone_reparent_dependencies(
    d: &DocumentState,
    id: &str,
) -> Result<BoneDependencyReport, Status> {
    if d.bone_record(id).is_none() {
        return Err(Status::error("MISSING_BONE", id));
    }
    let mut g = Graph::default();
    g.geometry(d);
    g.drawing_references(d);
    g.bindings(d);
    g.animation(d);
    let rig = d.rig().unwrap();
    rig.visit_rig_parents(d.hierarchy_order(), |child, parent| {
        g.edge(child.into(), R::RigParent, parent.into())
    });
    rig.visit_skeletal_references(
        |id| d.mesh(id).is_some(),
        |a, b, _| g.edge(a.into(), R::Reference, b.into()),
    );
    let mut incoming: HashMap<_, Vec<_>> = HashMap::new();
    for e in &g.edges {
        incoming.entry(&e.target).or_default().push(e);
    }
    let root = node(K::Bone, id);
    let mut pending = vec![root.clone()];
    let mut tree = HashSet::new();
    let mut affected = BTreeSet::new();
    let mut evidence = BTreeSet::new();
    while let Some(p) = pending.pop() {
        if !tree.insert(p.clone()) {
            continue;
        }
        for &e in incoming.get(&p).into_iter().flatten() {
            if e.relation == R::MotionWrites {
                continue;
            }
            affected.insert(e.source.clone());
            evidence.insert(e.clone());
            if matches!(e.relation, R::RigParent | R::DeformParent) {
                pending.push(e.source.clone());
            }
        }
    }
    let mut motions = BTreeSet::new();
    for target in affected.iter().chain(&tree) {
        for &e in incoming
            .get(target)
            .into_iter()
            .flatten()
            .filter(|e| e.relation == R::MotionWrites)
        {
            evidence.insert(e.clone());
            for &owner in incoming
                .get(&e.source)
                .into_iter()
                .flatten()
                .filter(|e| e.relation == R::Contains)
            {
                motions.insert(owner.source.clone());
                evidence.insert(owner.clone());
            }
        }
    }
    affected.extend(motions);
    affected.remove(&root);
    Ok(BoneDependencyReport {
        affected: affected.into_iter().collect(),
        evidence: evidence.into_iter().collect(),
    })
}

pub use zipzi_contract::authoring::reports::{InfluencePath, InfluenceReport};
pub struct ParameterInfluenceIndex {
    children: HashMap<DependencyNode, Vec<(R, DependencyNode)>>,
}
impl ParameterInfluenceIndex {
    pub fn new(d: &DocumentState) -> Self {
        let mut g = Graph::default();
        g.geometry(d);
        g.bindings(d);
        let mut children: HashMap<_, Vec<_>> = HashMap::new();
        for e in g.edges {
            let (parent, child) = match e.relation {
                R::Skinning | R::DeformParent => (e.target, e.source),
                R::ParameterAxis | R::BindingTarget | R::BlendTarget | R::GlueA | R::GlueB => {
                    (e.source, e.target)
                }
                _ => continue,
            };
            children
                .entry(parent)
                .or_default()
                .push((e.relation, child));
        }
        Self { children }
    }
    /// Each path starts with parameter, binding and direct target. Later hops are indirect effects.
    pub fn paths(&self, parameter: &str, offset: usize, limit: usize) -> InfluenceReport {
        let mut report = InfluenceReport::default();
        let mut unique = HashSet::new();
        let root = node(K::Parameter, parameter);
        let mut nodes = vec![root.clone()];
        let mut relations = Vec::new();
        let mut stack = vec![self.children.get(&root).into_iter().flatten()];
        let mut work = 0;
        while let Some(next) = stack.last_mut() {
            let Some((relation, child)) = next.next() else {
                stack.pop();
                nodes.pop();
                relations.pop();
                continue;
            };
            if work == 65_536 {
                report.truncated = true;
                break;
            }
            work += 1;
            if nodes.contains(child) {
                continue;
            }
            if nodes.len() == 64 {
                report.truncated = true;
                continue;
            }
            nodes.push(child.clone());
            relations.push(*relation);
            if nodes.len() >= 3 {
                if report.path_count >= offset && report.paths.len() < limit {
                    report.paths.push(InfluencePath {
                        nodes: nodes.clone(),
                        relations: relations.clone(),
                        blend: relations[1] == R::BlendTarget,
                    });
                }
                unique.insert(child);
                report.path_count += 1;
            }
            stack.push(self.children.get(child).into_iter().flatten());
        }
        report.unique_targets = unique.len();
        report.next_offset = offset
            .checked_add(report.paths.len())
            .filter(|n| *n < report.path_count && limit > 0);
        report
    }
}

pub use zipzi_contract::authoring::reports::AnimationDeletionImpact;
/// Compare actual candidate identities. The caller supplies the selected library item to
/// distinguish preserved registrations and content from unrelated surviving objects.
pub fn animation_deletion_impact(
    before: &DocumentState,
    after: &DocumentState,
    source: &str,
) -> Result<AnimationDeletionImpact, Status> {
    let mut report = AnimationDeletionImpact::default();
    let groups: HashSet<_> = after
        .motion_groups()
        .iter()
        .map(|g| g.id.as_str())
        .collect();
    let regs: HashSet<_> = after
        .motion_registrations()
        .map(|r| r.id.as_str())
        .collect();
    let roots: HashSet<_> = after.motion_roots().iter().map(|r| r.id.as_str()).collect();
    let mut found = before.motion(source).is_some() || before.expression(source).is_some();
    let mut preserved = BTreeSet::new();
    for g in before.motion_groups() {
        found |= g.id == source;
        if !groups.contains(g.id.as_str()) {
            report.removed.push(node(K::MotionGroup, &g.id));
        }
    }
    for (group, r) in before
        .motion_groups()
        .iter()
        .flat_map(|g| g.entries.iter().map(move |r| (Some(g.id.as_str()), r)))
        .chain(before.motion_roots().iter().map(|r| (None, r)))
    {
        found |= r.id == source;
        let registration = node(K::MotionRegistration, &r.id);
        let survives = regs.contains(r.id.as_str());
        if !survives {
            report.removed.push(registration.clone());
        } else if group.is_some() && roots.contains(r.id.as_str()) {
            report.migrated_to_root.push(registration.clone());
        }
        if r.id == source || group == Some(source) {
            if survives {
                preserved.insert(registration);
            }
            if after.motion(&r.clip_id).is_some() {
                preserved.insert(node(K::Motion, &r.clip_id));
            }
        }
    }
    if !found {
        return Err(Status::error("MISSING_ANIMATION_RESOURCE", source));
    }
    for id in before
        .motion_order()
        .iter()
        .filter(|id| after.motion(id).is_none())
    {
        let clip = before.motion(id).unwrap();
        report.removed.push(node(K::Motion, id));
        for t in clip.all_tracks() {
            report.removed.push(node(K::MotionTrack, t.id()));
            report
                .removed
                .extend(t.keys().map(|k| node(K::MotionKey, k.id)));
        }
        report
            .removed
            .extend(clip.events.iter().map(|e| node(K::MotionEvent, &e.id)));
    }
    for id in before
        .expression_order()
        .iter()
        .filter(|id| after.expression(id).is_none())
    {
        report.removed.push(node(K::Expression, id));
        report.removed.extend(
            before
                .expression(id)
                .unwrap()
                .entries
                .iter()
                .map(|e| node(K::ExpressionEntry, &e.id)),
        );
    }
    let deleted: HashSet<_> = report.removed.iter().collect();
    let mut retained = BTreeSet::new();
    let mut blockers = BTreeSet::new();
    let mut g = Graph::default();
    g.animation(before);
    for e in g.edges.into_iter().filter(|e| e.relation != R::Contains) {
        if deleted.contains(&e.source)
            && !deleted.contains(&e.target)
            && !preserved.contains(&e.target)
        {
            retained.insert(e.target);
        } else if deleted.contains(&e.target) && !deleted.contains(&e.source) {
            blockers.insert(e.source);
        }
    }
    report.preserved = preserved.into_iter().collect();
    report.blocked_by = blockers.into_iter().collect();
    report.retained_resources = retained.into_iter().collect();
    Ok(report)
}
