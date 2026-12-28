//! Bind geometry parents once. Slots, skin membership and Part ownership
//! intentionally do not contribute edges to this graph.
use crate::Status;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};
use zipzi_contract::skeleton::{
    ConstraintKind, MeshSkinning, Skeleton, SliderSource, SolverSource,
};

/// A typed source ID while binding, a table index during evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GeometryNode<T> {
    Bone(T),
    Warp(T),
}
use GeometryNode::{Bone, Warp};

/// All indices stored in poses and channel targets are in author order. Only
/// solver traversal uses the compact list; delayed bones never become roots.
#[derive(Clone, Debug)]
pub struct GeometryOrder {
    bones: Arc<HashMap<String, usize>>,
    warps: HashMap<String, usize>,
    parents: Vec<Option<GeometryNode<usize>>>,
    order: Vec<GeometryNode<usize>>,
    // Only mixed graphs need a per-bone Warp ancestor table.
    nearest: Option<Vec<Option<usize>>>,
    early: Vec<usize>,
}
impl<'a> From<&'a zipzi_contract::model::SpaceParentId> for GeometryNode<&'a str> {
    fn from(value: &'a zipzi_contract::model::SpaceParentId) -> Self {
        use zipzi_contract::model::SpaceParentId;
        match value {
            SpaceParentId::Bone(id) => Bone(id),
            SpaceParentId::Warp(id) => Warp(id),
        }
    }
}
impl GeometryOrder {
    pub fn from_model<'a>(
        bones: impl ExactSizeIterator<Item = &'a zipzi_contract::skeleton::Bone>,
        warps: impl ExactSizeIterator<Item = &'a zipzi_contract::model::Transform>,
    ) -> Result<Self, Status> {
        Self::prepare(
            bones.map(|b| (b.id.as_str(), b.parent_id.as_ref().map(Into::into))),
            warps.map(|w| (w.id.as_str(), w.parent_id.as_ref().map(Into::into))),
        )
    }
    /// A prepared solver can be shared after a value edit, but not after a
    /// Warp is reordered, inserted, removed or moved under another parent.
    pub fn matches_warps(&self, warps: &[zipzi_contract::model::Transform]) -> bool {
        warps.len() == self.warps.len()
            && warps.iter().enumerate().all(|(i, w)| {
                self.warps.get(&w.id) == Some(&i)
                    && match &w.parent_id {
                        None => self.parent(Warp(i)).is_none(),
                        Some(p) => self
                            .resolve(&w.id, p.into())
                            .is_ok_and(|j| self.parent(Warp(i)) == Some(j)),
                    }
            })
    }

    pub fn prepare<'a>(
        bones: impl ExactSizeIterator<Item = (&'a str, Option<GeometryNode<&'a str>>)>,
        warps: impl ExactSizeIterator<Item = (&'a str, Option<GeometryNode<&'a str>>)>,
    ) -> Result<Self, Status> {
        let n = bones.len();
        let m = warps.len();
        let count = n
            .checked_add(m)
            .ok_or_else(|| Status::error("GEOMETRY_BUDGET", "Geometry count overflow"))?;
        if count > zipzi_contract::binary_wire::MAX_ELEMENTS {
            return Err(Status::error("GEOMETRY_BUDGET", "Too many geometry nodes"));
        }
        let mut ids = Vec::new();
        ids.try_reserve_exact(count)
            .map_err(|_| Status::error("GEOMETRY_BUDGET", "Geometry index budget exceeded"))?;
        ids.extend(bones);
        ids.extend(warps);
        let mut bone_ids = HashMap::with_capacity(n);
        let mut warp_ids = HashMap::with_capacity(m);
        for (i, &(id, _)) in ids.iter().enumerate() {
            if i < n {
                if id.is_empty() || bone_ids.insert(id.to_owned(), i).is_some() {
                    return Err(Status::error("INVALID_BONE_ID", id));
                }
            } else if id.is_empty()
                || bone_ids.contains_key(id)
                || warp_ids.insert(id.to_owned(), i - n).is_some()
            {
                return Err(Status::error("INVALID_WARP_ID", id));
            }
        }
        let mut plan = Self {
            bones: Arc::new(bone_ids),
            warps: warp_ids,
            parents: Vec::with_capacity(count),
            order: Vec::with_capacity(count),
            nearest: (m != 0).then(|| vec![None; n]),
            early: Vec::with_capacity(n),
        };
        let mut children = vec![Vec::new(); count];
        let mut stack = Vec::new();
        for (index, &(id, parent)) in ids.iter().enumerate() {
            let parent = parent.map(|p| plan.resolve(id, p)).transpose()?;
            plan.parents.push(parent);
            if let Some(p) = parent {
                children[plan.offset(p)].push(index);
            } else {
                stack.push(index);
            }
        }
        // Iterative DFS is stable even when children precede parents in storage.
        stack.reverse();
        while let Some(i) = stack.pop() {
            if i < n {
                if let Some(nearest) = &mut plan.nearest {
                    nearest[i] = match plan.parents[i] {
                        Some(Warp(w)) => Some(w),
                        Some(Bone(b)) => nearest[b],
                        None => None,
                    };
                }
                if plan.is_early(i) {
                    plan.early.push(i);
                }
                plan.order.push(Bone(i));
            } else {
                plan.order.push(Warp(i - n));
            }
            stack.extend(children[i].iter().rev());
        }
        if plan.order.len() != count {
            // Find an actual cycle (the first unvisited node may be its descendant).
            let mut visited = vec![false; count];
            for &node in &plan.order {
                visited[plan.offset(node)] = true;
            }
            let mut i = visited.iter().position(|v| !*v).unwrap();
            let mut path = Vec::new();
            while !visited[i] {
                visited[i] = true;
                path.push(i);
                i = plan.offset(plan.parents[i].unwrap());
            }
            let start = path.iter().position(|&j| j == i).unwrap();
            path.push(i);
            let cycle = &path[start..];
            let code = if cycle.iter().all(|&j| j < n) {
                "BONE_CYCLE"
            } else {
                "GEOMETRY_CYCLE"
            };
            return Err(Status::error(
                code,
                cycle
                    .iter()
                    .map(|&j| ids[j].0)
                    .collect::<Vec<_>>()
                    .join(" -> "),
            ));
        }
        Ok(plan)
    }

    fn offset(&self, node: GeometryNode<usize>) -> usize {
        match node {
            Bone(i) => i,
            Warp(i) => self.bones.len() + i,
        }
    }
    pub fn resolve(
        &self,
        owner: &str,
        node: GeometryNode<&str>,
    ) -> Result<GeometryNode<usize>, Status> {
        match node {
            Bone(id) => self
                .bones
                .get(id)
                .copied()
                .map(Bone)
                .ok_or_else(|| Status::error("MISSING_PARENT_BONE", format!("{owner}: {id}"))),
            Warp(id) => self
                .warps
                .get(id)
                .copied()
                .map(Warp)
                .ok_or_else(|| Status::error("MISSING_PARENT_WARP", format!("{owner}: {id}"))),
        }
    }
    pub fn bone_indices(&self) -> &Arc<HashMap<String, usize>> {
        &self.bones
    }
    pub fn warp_indices(&self) -> &HashMap<String, usize> {
        &self.warps
    }
    pub fn parent(&self, node: GeometryNode<usize>) -> Option<GeometryNode<usize>> {
        self.parents[self.offset(node)]
    }
    /// A Warp parent belongs to the later geometry pass, outside skeletal FK.
    #[inline]
    pub(crate) fn parent_bone(&self, bone: usize) -> Option<usize> {
        match self.parent(Bone(bone)) {
            Some(Bone(parent)) => Some(parent),
            _ => None,
        }
    }
    pub fn order(&self) -> &[GeometryNode<usize>] {
        &self.order
    }
    pub fn nearest_warp(&self, bone: usize) -> Option<usize> {
        self.nearest.as_ref()?[bone]
    }
    /// Compact solver position -> global bone slot.
    pub fn early(&self) -> &[usize] {
        &self.early
    }
    /// A bone can be solved before Warps exactly when it has no Warp ancestor.
    pub fn is_early(&self, bone: usize) -> bool {
        self.nearest_warp(bone).is_none()
    }

    /// Collect all incompatible references in a single authoring operation.
    /// Only blocked edges need storage. The graph stays immutable.
    pub fn dependencies<'a>(&self) -> GeometryDependencies<'_, 'a> {
        GeometryDependencies {
            graph: self,
            blocked: Default::default(),
        }
    }

    pub fn require_early(&self, owner: &str, id: &str) -> Result<usize, Status> {
        let mut check = self.dependencies();
        let index = check.require("", owner, id)?;
        check.finish()?;
        Ok(index)
    }

    pub fn require_slider_output(
        &self,
        slider: &str,
        motion: &str,
        output: &str,
        id: &str,
    ) -> Result<usize, Status> {
        let mut check = self.dependencies();
        let index = check.record(Dependency::slider(slider, motion, output), id)?;
        check.finish()?;
        Ok(index)
    }

    pub fn validate_skinning(&self, owner: &str, binding: &MeshSkinning) -> Result<(), Status> {
        let mut check = self.dependencies();
        check.skinning(owner, binding)?;
        check.finish()
    }

    pub fn validate_rig(&self, rig: &Skeleton) -> Result<(), Status> {
        let mut check = self.dependencies();
        check.rig(rig)?;
        check.finish()
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Dependency<'a> {
    role: &'static str,
    owner: &'a str,
    via: Option<(&'a str, &'a str)>,
}

impl<'a> Dependency<'a> {
    fn slider(owner: &'a str, motion: &'a str, output: &'a str) -> Self {
        Self {
            role: "slider",
            owner,
            via: Some((motion, output)),
        }
    }

    fn write_path(&self, message: &mut String, bone: &str) {
        use std::fmt::Write;
        if !self.role.is_empty() {
            message.push_str(self.role);
            message.push(' ');
        }
        if let Some((motion, output)) = self.via {
            let _ = write!(message, "{} -> {motion} -> {output} -> ", self.owner);
        } else if !self.owner.is_empty() && self.owner != bone {
            message.push_str(self.owner);
            message.push_str(" -> ");
        }
        message.push_str(bone);
    }
}

/// A bone can be registered on many vertices. Report each consumer and
/// property path once, independently of vertex count or insertion order.
#[must_use]
pub struct GeometryDependencies<'g, 'a> {
    graph: &'g GeometryOrder,
    blocked: BTreeMap<usize, BTreeSet<Dependency<'a>>>,
}
impl<'a> GeometryDependencies<'_, 'a> {
    fn record(&mut self, dependency: Dependency<'a>, id: &str) -> Result<usize, Status> {
        let &i = self.graph.bones.get(id).ok_or_else(|| {
            let mut path = String::new();
            dependency.write_path(&mut path, id);
            Status::error("MISSING_BONE", path)
        })?;
        if !self.graph.is_early(i) {
            self.blocked.entry(i).or_default().insert(dependency);
        }
        Ok(i)
    }

    fn require(&mut self, role: &'static str, owner: &'a str, id: &str) -> Result<usize, Status> {
        self.record(
            Dependency {
                role,
                owner,
                via: None,
            },
            id,
        )
    }

    /// Indirect outputs count even for inactive or zero-mix sliders.
    pub fn slider_output(
        &mut self,
        slider: &'a str,
        motion: &'a str,
        output: &'a str,
        id: &str,
    ) -> Result<(), Status> {
        self.record(Dependency::slider(slider, motion, output), id)?;
        Ok(())
    }

    pub fn finish(self) -> Result<(), Status> {
        if self.blocked.is_empty() {
            return Ok(());
        }
        use std::fmt::Write;
        let graph = self.graph;
        let mut names = vec![""; graph.parents.len()];
        for (name, &index) in graph.bones.iter() {
            names[index] = name;
        }
        for (name, &index) in &graph.warps {
            names[graph.offset(Warp(index))] = name;
        }
        // Emit each long ancestor suffix once. A shared path still names
        // its join bone and nearest Warp so a deep chain stays linear in size.
        let mut seen = vec![false; graph.bones.len()];
        let mut message = String::new();
        for (index, consumers) in self.blocked {
            for edge in consumers {
                edge.write_path(&mut message, names[index]);
                let mut current = Bone(index);
                while let Some(parent) = graph.parent(current) {
                    let _ = write!(message, " -> {}", names[graph.offset(parent)]);
                    let Bone(i) = parent else { break };
                    if seen[i] && matches!(graph.parent(parent), Some(Bone(_))) {
                        let warp = graph.nearest_warp(i).expect("restricted ancestor");
                        let _ = write!(message, " -> … -> {}", names[graph.offset(Warp(warp))]);
                        break;
                    }
                    seen[i] = true;
                    current = parent;
                }
                message.push('\n');
            }
        }
        message.push_str("A bone below a Warp cannot drive the skeleton or skinning. Move it out of the Warp or remove these dependencies first.");
        Err(Status::error("BONE_UNDER_WARP", message))
    }

    pub fn skinning(&mut self, owner: &'a str, binding: &MeshSkinning) -> Result<(), Status> {
        for vertex in binding.vertices.iter() {
            // A zero weight still registers a bone for subsequent editing.
            for entry in &vertex.influences {
                self.require("weight", owner, &entry.bind.bone_id)?;
            }
        }
        Ok(())
    }
    pub fn rig(&mut self, rig: &'a Skeleton) -> Result<(), Status> {
        if self.graph.early.len() == self.graph.bones.len() {
            return Ok(());
        }
        for b in &rig.bones {
            if b.motion_space.is_some() {
                self.require("MotionSpace", &b.id, &b.id)?;
            }
            if b.surface_anchor.is_some() {
                self.require("SurfaceAnchor", &b.id, &b.id)?;
            }
        }
        for slot in &rig.slots {
            self.require("slot", &slot.id, &slot.bone_id)?;
            for member in &slot.members {
                if let Some(skin) = member.control().and_then(|s| s.skinning.as_ref()) {
                    self.skinning(member.target_id(), skin)?;
                }
            }
        }
        for (skin, ids) in &rig.skin_bones {
            for id in ids {
                self.require("skin", skin, id)?;
            }
        }
        for id in &rig.skin_required {
            self.require("skin", "", id)?;
        }
        for c in &rig.constraints {
            for id in &c.bones {
                self.require("constraint", &c.id, id)?;
            }
            match &c.kind {
                ConstraintKind::Function { inputs, .. } => {
                    for input in inputs.values() {
                        if let SolverSource::LocalRotation { bone } = input {
                            self.require("function input", &c.id, bone)?;
                        }
                    }
                }
                ConstraintKind::Slider {
                    source: SliderSource::Bone { bone, .. },
                    ..
                } => {
                    self.require("slider source", &c.id, bone)?;
                }
                ConstraintKind::Slider { .. } | ConstraintKind::Path { .. } => {}
                ConstraintKind::Transform { .. }
                | ConstraintKind::Ik { .. }
                | ConstraintKind::Physics(_) => {
                    self.require("constraint target", &c.id, &c.target)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoneTree, Vec2};
    use zipzi_contract::skeleton::{
        Bone as BoneData, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex,
        RigConstraint,
    };

    fn mixed() -> GeometryOrder {
        GeometryOrder::prepare(
            [
                ("d", Some(Warp("w2"))),
                ("c", Some(Bone("b"))),
                ("a2", Some(Bone("a"))),
                ("b", Some(Warp("w"))),
                ("a", None),
                ("root", None),
            ]
            .into_iter(),
            [("w2", Some(Bone("c"))), ("w", Some(Bone("a")))].into_iter(),
        )
        .unwrap()
    }
    #[test]
    fn interleaving_uses_nearest_warp_and_global_indices() {
        let g = mixed();
        assert_eq!(g.early(), [4, 2, 5]);
        assert_eq!(
            g.order(),
            [
                Bone(4),
                Bone(2),
                Warp(1),
                Bone(3),
                Bone(1),
                Warp(0),
                Bone(0),
                Bone(5)
            ]
        );
        for &b in g.early() {
            assert!(g.is_early(b));
            assert_eq!(g.nearest_warp(b), None);
        }
        for (b, w) in [(3, 1), (1, 1), (0, 0)] {
            assert_eq!(g.nearest_warp(b), Some(w));
            assert!(!g.is_early(b));
        }
        let bones = ["d", "c", "a2", "b", "a", "root"].map(|id| BoneData {
            id: id.into(),
            name: id.into(),
            parent_id: None,
            length: 1.,
            inherit: Default::default(),
            motion_space: None,
            surface_anchor: None,
            setup: BoneLocal {
                x: 2.,
                ..Default::default()
            },
            ..Default::default()
        });
        let tree = BoneTree::from_geometry(&bones, g).unwrap();
        let worlds = tree.evaluate(tree.setup()).unwrap();
        assert_eq!(worlds.len(), bones.len());
        assert_eq!(worlds[2].origin, [4., 0.]);
        assert_eq!(worlds[4].origin, [2., 0.]);
        assert_eq!(worlds[5].origin, [2., 0.]);
        // Never evaluate a downstream local as a model-space root.
        for i in [0, 1, 3] {
            assert_eq!(worlds[i].origin, [0., 0.]);
        }
    }

    #[test]
    fn solver_can_be_empty() {
        let g = GeometryOrder::prepare(
            [("b", Some(Bone("a"))), ("a", Some(Warp("w")))].into_iter(),
            [("w", None)].into_iter(),
        )
        .unwrap();
        assert!(g.early().is_empty());
        assert_eq!(g.order(), [Warp(0), Bone(1), Bone(0)]);
        assert!(GeometryOrder::prepare([].into_iter(), [].into_iter())
            .unwrap()
            .order()
            .is_empty());
    }

    #[test]
    fn late_bones_cannot_be_targets_inputs_or_zero_weight_references() {
        let g = mixed();
        let mut rig = Skeleton {
            constraints: vec![RigConstraint {
                id: "aim".into(),
                name: String::new(),
                target: "c".into(),
                bones: vec!["a".into()],
                kind: ConstraintKind::Ik {
                    scale_y: Default::default(),
                },
                globals: vec![],
                setup: Default::default(),
                skin_required: true,
                legacy_spine_42: false,
            }],
            ..Default::default()
        };
        let error = g.validate_rig(&rig).unwrap_err();
        assert_eq!(error.code, "BONE_UNDER_WARP");
        assert!(error.message.contains("aim -> c -> b -> w"));
        rig.constraints[0].target = "root".into();
        g.validate_rig(&rig).unwrap();
        rig.constraints[0].kind = ConstraintKind::Function {
            inputs: [(
                "input".into(),
                SolverSource::LocalRotation { bone: "d".into() },
            )]
            .into(),
            outputs: vec![],
            after: None,
        };
        assert!(g
            .validate_rig(&rig)
            .unwrap_err()
            .message
            .contains("aim -> d -> w2"));
        rig.constraints.clear();
        rig.skin_bones.insert("inactive".into(), vec!["c".into()]);
        assert!(g
            .validate_rig(&rig)
            .unwrap_err()
            .message
            .contains("inactive -> c -> b -> w"));
        let skin = MeshSkinning {
            reference: None,
            vertices: vec![MeshSkinVertex {
                vertex_id: 1,
                influences: [("a", 1.), ("c", 0.)]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (id, weight))| MeshSkinInfluence {
                        id: (i + 1) as u32,
                        bind: BoneInfluence {
                            bone_id: id.into(),
                            local: Vec2::default(),
                            weight,
                        },
                    })
                    .collect(),
            }]
            .into(),
        };
        assert!(g
            .validate_skinning("mesh", &skin)
            .unwrap_err()
            .message
            .contains("mesh -> c -> b -> w"));
    }

    #[test]
    fn all_blocked_edges_have_deterministic_deduplicated_paths() {
        let graph = mixed();
        let mut rig = Skeleton::default();
        rig.skin_bones
            .insert("unused".into(), vec!["c".into(), "d".into()]);
        let report = |outputs: [&str; 3]| {
            let mut check = graph.dependencies();
            check.rig(&rig).unwrap();
            for output in outputs {
                check
                    .slider_output("controller", "clip", output, "c")
                    .unwrap();
            }
            check.finish().unwrap_err()
        };
        let error = report(["a", "z", "a"]);
        assert_eq!(error.code, "BONE_UNDER_WARP");
        assert_eq!(error.message, report(["z", "a", "z"]).message);
        for path in [
            "skin unused -> c -> b -> w",
            "skin unused -> d -> w2",
            "slider controller -> clip -> a -> c -> b -> w",
            "slider controller -> clip -> z -> c -> b -> w",
        ] {
            assert_eq!(error.message.matches(path).count(), 1, "{error:?}");
        }
    }

    #[test]
    fn type_confusion_missing_duplicate_and_cycles_fail_before_sampling() {
        let graph = |bone, warp| {
            GeometryOrder::prepare(
                [("child", Some(Bone("b"))), ("b", bone)].into_iter(),
                [("w", warp)].into_iter(),
            )
            .unwrap_err()
        };
        assert_eq!(graph(Some(Bone("w")), None).code, "MISSING_PARENT_BONE");
        assert_eq!(
            graph(Some(Warp("missing")), None).code,
            "MISSING_PARENT_WARP"
        );
        assert_eq!(graph(Some(Bone("b")), None).code, "BONE_CYCLE");
        let error = graph(Some(Warp("w")), Some(Bone("b")));
        assert_eq!(error.code, "GEOMETRY_CYCLE");
        assert_eq!(error.message, "b -> w -> b");
        assert_eq!(
            GeometryOrder::prepare([("b", None)].into_iter(), [("b", None)].into_iter())
                .unwrap_err()
                .code,
            "INVALID_WARP_ID"
        );
    }
    #[test]
    fn blocked_chain_reports_all_owners_without_expanding_the_same_tail_for_each_bone() {
        let ids: Vec<_> = (0..2000).map(|n| n.to_string()).collect();
        let graph = GeometryOrder::prepare(
            ids.iter().enumerate().map(|(i, s)| {
                (
                    s.as_str(),
                    Some(
                        ids.get(i + 1)
                            .map_or(Warp("face"), |next| Bone(next.as_str())),
                    ),
                )
            }),
            [("face", None)].into_iter(),
        )
        .unwrap();
        let rig = Skeleton {
            skin_bones: [("unused".into(), ids.clone())].into_iter().collect(),
            ..Default::default()
        };
        let error = graph.validate_rig(&rig).unwrap_err();
        assert_eq!(error.code, "BONE_UNDER_WARP");
        let mut lines = error.message.lines();
        let first = lines.next().unwrap();
        assert!(first.starts_with("skin unused -> 0 -> 1 -> 2 -> "));
        assert!(first.ends_with(" -> 1999 -> face"));
        for id in &ids[1..] {
            let row = lines.next().unwrap();
            assert!(row.starts_with(&format!("skin unused -> {id} -> ")));
            assert!(row.ends_with(" -> face"));
            assert!(row.matches(" -> ").count() <= 4);
        }
    }

    #[test]
    fn long_reversed_chain_keeps_sibling_order_without_recursion() {
        let ids: Vec<String> = (0..20_000).map(|i| i.to_string()).collect();
        let g = GeometryOrder::prepare(
            ids.iter()
                .enumerate()
                .map(|(i, s)| (s.as_str(), ids.get(i + 1).map(|s| Bone(s.as_str())))),
            [].into_iter(),
        )
        .unwrap();
        assert!(g.early().iter().copied().eq((0..ids.len()).rev()));
        assert!(g.nearest.is_none());
        assert!(g.early().iter().all(|&i| g.is_early(i)));
    }
}
