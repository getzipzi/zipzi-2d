//! Authoring dependencies. Edges carry stable identities; display names do not participate.
use std::collections::{BTreeSet, HashMap, HashSet};
use zipzi_contract::authoring::ObjectKind as K;
use zipzi_contract::document::NumericBinding;
use zipzi_core::{
    document::{AttachmentRef, ExpressionTarget, MotionTrackTarget, MotionTrackView},
    state::DocumentState,
    BlendShapeTargetKind, SceneTrack, SpaceParentId, Status,
};

pub use zipzi_contract::authoring::reports::{
    DependencyEdge, DependencyNode, DependencyRelation, DependencyRole, DependencySpecial,
};
use DependencyRelation as R;
fn space_node(parent: &SpaceParentId) -> DependencyNode {
    match parent {
        SpaceParentId::Bone(id) => node(K::Bone, id),
        SpaceParentId::Warp(id) => node(K::Transform, id),
    }
}
fn node(k: K, id: &str) -> DependencyNode {
    DependencyNode::object(k, id)
}
/// Extra context displayed alongside an edge in the Editor's object index.
#[derive(Clone, Copy)]
pub enum DependencyDetail<'a> {
    Text(&'a str),
    Axis(usize),
    ModelChannel(&'a str),
    Unresolved(&'a str, &'a str),
}

struct Relations<'a>(&'a mut dyn FnMut(DependencyEdge, DependencyDetail<'_>));

impl Relations<'_> {
    fn edge(&mut self, source: DependencyNode, relation: R, target: DependencyNode) {
        self.detail(source, relation, target, DependencyDetail::Text(""));
    }

    fn detail(
        &mut self,
        source: DependencyNode,
        relation: R,
        target: DependencyNode,
        detail: DependencyDetail<'_>,
    ) {
        if !target.id.is_empty() {
            self.0(
                DependencyEdge {
                    source,
                    relation,
                    target,
                },
                detail,
            );
        }
    }

    fn unresolved(&mut self, source: DependencyNode, relation: R, category: &str, id: &str) {
        self.detail(
            source,
            relation,
            DependencyNode::unresolved(category, id),
            DependencyDetail::Unresolved(category, id),
        );
    }

    fn skinning(&mut self, source: DependencyNode, skin: &zipzi_core::skeleton::MeshSkinning) {
        for (bone, active) in skin.referenced_bones() {
            let (rel, label) = if active {
                (R::Skinning, "")
            } else {
                (R::Reference, "zero-weight bone")
            };
            self.detail(
                source.clone(),
                rel,
                node(K::Bone, bone),
                DependencyDetail::Text(label),
            );
        }
    }

    fn space(&mut self, source: DependencyNode, parent: &Option<SpaceParentId>) {
        if let Some(parent) = parent {
            self.edge(source, R::DeformParent, space_node(parent));
        }
    }
    fn geometry(&mut self, doc: &DocumentState) {
        for id in doc.transform_order() {
            let t = doc.transform(id).unwrap();
            self.space(node(K::Transform, id), &t.parent_id);
            if let Some(s) = &t.warp_skinning {
                self.skinning(node(K::Transform, id), &s.binding);
            }
        }
        for id in doc.mesh_order() {
            let m = doc.mesh(id).unwrap();
            self.space(node(K::Mesh, id), &m.parent_id);
            if let Some(seq) = &m.sequence {
                let mut seen = HashSet::new();
                for frame in &seq.frames {
                    if seen.insert(&frame.asset) {
                        self.detail(
                            node(K::Mesh, id),
                            R::Reference,
                            zipzi_core::skeleton::SkeletalNode::Texture(&frame.asset).into(),
                            DependencyDetail::Text("sequence frame"),
                        );
                    }
                }
            }
            if let Some(skin) = &m.skinning {
                self.skinning(node(K::Mesh, id), skin);
            }
        }
        if let Some(rig) = doc.rig() {
            for member in rig.members() {
                if let Some(skin) = member.control().and_then(|shape| shape.skinning.as_ref()) {
                    self.skinning(node(K::ControlShape, member.target_id()), skin);
                }
            }
        }
        for id in doc.bone_order() {
            let bone = doc.bone(id).unwrap();
            self.space(node(K::Bone, id), &bone.parent_id);
            if let Some(anchor) = &bone.surface_anchor {
                self.edge(
                    node(K::Bone, id),
                    R::SurfaceAnchor,
                    space_node(&anchor.source),
                );
            }
        }
        for id in doc.glue_order() {
            let g = doc.glue(id).unwrap();
            self.edge(node(K::Glue, id), R::GlueA, node(K::Mesh, &g.mesh_a_id));
            self.edge(node(K::Glue, id), R::GlueB, node(K::Mesh, &g.mesh_b_id));
        }
    }
    fn drawing_references(
        &mut self,
        doc: &DocumentState,
        groups: &[zipzi_core::draw_order::DrawOrderGroup],
    ) {
        for group in groups {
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
        visit_mask_dependencies(doc, |edge| self.0(edge, DependencyDetail::Text("")));
        for area in doc.model3_settings().hit_areas.iter().flatten() {
            use zipzi_contract::document::ModelTargetRef;
            let target = match &area.mesh {
                ModelTargetRef::Resolved { object_id } => node(K::Mesh, object_id),
                ModelTargetRef::Unresolved { runtime_id } => {
                    self.unresolved(
                        node(K::ModelHitArea, &area.id),
                        R::HitArea,
                        "hit area",
                        runtime_id,
                    );
                    continue;
                }
                ModelTargetRef::Unspecified => continue,
            };
            self.edge(node(K::ModelHitArea, &area.id), R::HitArea, target);
        }
    }
    fn bindings(&mut self, doc: &DocumentState) {
        let mut binding =
            |b: DependencyNode, target: DependencyNode, axes: &[zipzi_core::BindingAxis]| {
                for a in axes.iter().filter(|a| !a.parameter_id.is_empty()) {
                    self.detail(
                        node(K::Parameter, &a.parameter_id),
                        R::ParameterAxis,
                        b.clone(),
                        DependencyDetail::Axis(a.keys.len()),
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
            binding(node(K::SceneBinding, id), scene_binding_target(b), &b.axes);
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
            if let Some(table) = doc
                .blend_key_table(&b.key_table_id)
                .filter(|t| !t.parameter_id.is_empty())
            {
                self.detail(
                    node(K::Parameter, &table.parameter_id),
                    R::ParameterAxis,
                    node(K::BlendBinding, id),
                    DependencyDetail::Axis(table.keys.len()),
                );
            }
            self.edge(
                node(K::BlendBinding, id),
                R::BlendTarget,
                blend_binding_target(b),
            );
        }
    }
    fn motion_tracks(&mut self, d: &DocumentState, id: &str) {
        let Some(clip) = d.motion(id) else { return };
        for t in clip.all_tracks() {
            let track = node(K::MotionTrack, t.id());
            self.edge(node(K::Motion, id), R::Contains, track.clone());
            if let MotionTrackView::Numeric(NumericBinding::Motion(c)) = t {
                use zipzi_core::function::PropertyKey as P;
                let target = match &c.target {
                    MotionTrackTarget::Property {
                        key: P::PartOrder { part },
                    } => node(K::Part, part),
                    MotionTrackTarget::Property {
                        key: P::Bone { bone, .. },
                    } => node(K::Bone, bone),
                    MotionTrackTarget::Property {
                        key: P::WarpPoints { deformer } | P::WarpAppearance { deformer, .. },
                    } => node(K::Transform, deformer),
                    MotionTrackTarget::Property {
                        key: P::GlueIntensity { glue },
                    } => node(K::Glue, glue),
                    MotionTrackTarget::Property {
                        key:
                            zipzi_core::function::PropertyKey::Parameter {
                                parameter: parameter_id,
                            },
                    } => node(K::Parameter, parameter_id),
                    MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::MeshAppearance { mesh: mesh_id, .. },
                    } => node(K::Mesh, mesh_id),
                    MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::PartOpacity { part: part_id },
                    } => node(K::Part, part_id),
                    MotionTrackTarget::Model { .. } | MotionTrackTarget::Property { .. } => {
                        DependencyNode::special(DependencySpecial::Document, d.id())
                    }
                    MotionTrackTarget::Unresolved {
                        category,
                        runtime_id,
                    } => {
                        self.unresolved(track, R::MotionWrites, category, runtime_id);
                        continue;
                    }
                    MotionTrackTarget::Unspecified => {
                        self.unresolved(track, R::MotionWrites, "NeedsConfiguration", t.id());
                        continue;
                    }
                };
                let detail = match &c.target {
                    MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::ModelOpacity,
                    } => DependencyDetail::ModelChannel("Opacity"),
                    MotionTrackTarget::Model { runtime_id } => {
                        DependencyDetail::ModelChannel(runtime_id)
                    }
                    _ => DependencyDetail::Text(""),
                };
                self.detail(track, R::MotionWrites, target, detail);
            } else {
                if let MotionTrackView::Warp(id, _) = t {
                    self.edge(track.clone(), R::MotionWrites, node(K::Transform, id));
                }
                if let MotionTrackView::Attachment(a) = t {
                    for p in a.selected_placeholders() {
                        self.detail(
                            track.clone(),
                            R::Reference,
                            DependencyNode::special(DependencySpecial::Placeholder, p),
                            DependencyDetail::Text("selects"),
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
    fn animation(&mut self, d: &DocumentState) {
        for entry in d.motion_registrations() {
            self.edge(
                node(K::MotionRegistration, &entry.id),
                R::Resource,
                node(K::Motion, &entry.clip_id),
            );
            if let Some(sound) = &entry.sound {
                let source = node(K::MotionRegistration, &entry.id);
                match sound {
                    AttachmentRef::Resolved { attachment_id } => {
                        self.edge(source, R::Resource, node(K::Attachment, attachment_id))
                    }
                    AttachmentRef::Unresolved { path } => {
                        self.unresolved(source, R::Resource, "sound", path)
                    }
                }
            }
        }
        for id in d.motion_order() {
            self.motion_tracks(d, id);
        }
        for id in d.expression_order() {
            for e in &d.expression(id).unwrap().entries {
                let Some(target) = expression_target(&e.target) else {
                    continue;
                };
                let detail = match &e.target {
                    ExpressionTarget::Unresolved { runtime_id } => {
                        DependencyDetail::Unresolved("expression parameter", runtime_id)
                    }
                    _ => DependencyDetail::Text(""),
                };
                self.detail(
                    node(K::ExpressionEntry, &e.id),
                    R::ExpressionWrites,
                    target,
                    detail,
                );
            }
        }
    }
}

pub fn scene_binding_target(binding: &zipzi_core::SceneBinding) -> DependencyNode {
    let kind = match binding.track {
        SceneTrack::Part { .. } => K::Part,
        SceneTrack::Properties(ref table) => match table.target {
            SpaceParentId::Bone(_) => K::Bone,
            SpaceParentId::Warp(_) => K::Transform,
        },
    };
    node(kind, binding.target_id())
}

pub fn blend_binding_target(binding: &zipzi_core::BlendShapeBinding) -> DependencyNode {
    let kind = match binding.target_kind {
        BlendShapeTargetKind::Mesh => K::Mesh,
        BlendShapeTargetKind::Warp => K::Transform,
        BlendShapeTargetKind::Bone => K::Bone,
        BlendShapeTargetKind::Part => K::Part,
        BlendShapeTargetKind::Glue => K::Glue,
        BlendShapeTargetKind::Offscreen => K::Offscreen,
    };
    node(kind, &binding.target_id)
}

pub fn expression_target(target: &ExpressionTarget) -> Option<DependencyNode> {
    match target {
        ExpressionTarget::Resolved { parameter_id } => Some(node(K::Parameter, parameter_id)),
        ExpressionTarget::Unresolved { runtime_id } => Some(DependencyNode::unresolved(
            "expression parameter",
            runtime_id,
        )),
        ExpressionTarget::Unspecified => None,
    }
}

/// Enumerate masks in scene order, including Offscreen masks.
pub fn visit_mask_dependencies(doc: &DocumentState, mut visit: impl FnMut(DependencyEdge)) {
    for reference in doc.mask_references().filter(|r| !r.mask_id.is_empty()) {
        visit(DependencyEdge {
            source: node(reference.owner_kind, reference.owner_id),
            relation: R::Mask,
            target: node(K::Mesh, reference.mask_id),
        });
    }
}

/// Visit only track ownership, targets and references for one motion.
/// Registration and sound edges belong to the document library.
pub fn visit_motion_track_dependencies(
    doc: &DocumentState,
    motion: &str,
    mut visit: impl FnMut(DependencyEdge, DependencyDetail<'_>),
) {
    Relations(&mut visit).motion_tracks(doc, motion);
}

/// Enumerate the common model relationships once, independently of UI projections.
pub fn visit_authoring_dependencies(
    doc: &DocumentState,
    groups: &[zipzi_core::draw_order::DrawOrderGroup],
    mut visit: impl FnMut(DependencyEdge, DependencyDetail<'_>),
) {
    let mut g = Relations(&mut visit);
    g.geometry(doc);
    g.drawing_references(doc, groups);
    g.bindings(doc);
    g.animation(doc);
    if let Some(rig) = doc.rig() {
        rig.visit_rig_parents(doc.hierarchy_order(), |child, parent| {
            g.edge(child.into(), R::RigParent, parent.into())
        });
        rig.visit_skeletal_references(
            |id| doc.mesh(id).is_some(),
            |source, target, detail| {
                g.detail(
                    source.into(),
                    R::Reference,
                    target.into(),
                    DependencyDetail::Text(detail),
                )
            },
        );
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
    let mut edges = Vec::new();
    visit_authoring_dependencies(d, &zipzi_core::draw_order::resolved_groups(d), |e, _| {
        edges.push(e)
    });
    let mut incoming: HashMap<_, Vec<_>> = HashMap::new();
    for e in &edges {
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
            if matches!(
                e.relation,
                R::RigParent | R::DeformParent | R::SurfaceAnchor
            ) {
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
#[derive(Debug, Clone, Default)]
pub struct ParameterInfluenceIndex {
    // Keyed by ordinary binding ID. Opacity, BlendShapes and solver
    // outputs on the same object never enter independent sampling.
    surface_drivers: HashMap<String, BTreeSet<DependencyNode>>,
    bindings: HashMap<DependencyNode, Vec<(R, DependencyNode)>>,
    geometry: HashMap<DependencyNode, Vec<(R, DependencyNode)>>,
}
impl ParameterInfluenceIndex {
    pub fn new(d: &DocumentState) -> Self {
        let mut index = Self::default();
        let mut visit = |e: DependencyEdge, _detail: DependencyDetail<'_>| index.insert(d, &e);
        let mut g = Relations(&mut visit);
        g.geometry(d);
        g.bindings(d);
        index
    }

    pub fn surface_drivers(&self, binding: &str) -> impl Iterator<Item = &DependencyNode> {
        self.surface_drivers.get(binding).into_iter().flatten()
    }

    pub fn insert(&mut self, doc: &DocumentState, e: &DependencyEdge) {
        if e.relation == R::SurfaceAnchor {
            // The prepared surface has admitted this entire chain.
            let mut source = Some(e.target.id.as_str());
            while let Some(id) = source {
                for binding in doc.bindings_for_scene(id) {
                    if binding
                        .track
                        .properties()
                        .is_some_and(|samples| samples.has_geometry())
                    {
                        self.surface_drivers
                            .entry(binding.id.clone())
                            .or_default()
                            .insert(e.source.clone());
                    }
                }
                source = doc.scene_deformer_parent(id).filter(|p| !p.is_empty());
            }
        }
        let (edges, parent, child) = match e.relation {
            R::Skinning | R::DeformParent | R::SurfaceAnchor => {
                (&mut self.geometry, &e.target, &e.source)
            }
            R::GlueA | R::GlueB => (&mut self.geometry, &e.source, &e.target),
            R::ParameterAxis | R::BindingTarget | R::BlendTarget => {
                (&mut self.bindings, &e.source, &e.target)
            }
            _ => return,
        };
        edges
            .entry(parent.clone())
            .or_default()
            .push((e.relation, child.clone()));
    }

    pub fn same_geometry(&self, other: &Self) -> bool {
        self.geometry == other.geometry && self.surface_drivers == other.surface_drivers
    }

    /// Each path starts with parameter, binding and direct target. Later hops are indirect effects.
    pub fn paths(&self, parameter: &str, offset: usize, limit: usize) -> InfluenceReport {
        let mut report = InfluenceReport::default();
        let mut unique = HashSet::new();
        let root = node(K::Parameter, parameter);
        let mut nodes = vec![root.clone()];
        let mut relations = Vec::new();
        let mut stack = vec![self.bindings.get(&root).into_iter().flatten()];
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
            if *relation == R::SurfaceAnchor
                && !self
                    .surface_drivers
                    .get(&nodes[1].id)
                    .is_some_and(|targets| targets.contains(child))
            {
                continue;
            }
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
            let edges = if nodes.len() < 3 {
                &self.bindings
            } else {
                &self.geometry
            };
            stack.push(edges.get(child).into_iter().flatten());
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
    let mut edges = Vec::new();
    Relations(&mut |e, _| edges.push(e)).animation(before);
    for e in edges.into_iter().filter(|e| e.relation != R::Contains) {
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
