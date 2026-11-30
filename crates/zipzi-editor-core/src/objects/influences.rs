//! Direct parameter targets and transitive deformation/Glue influence paths.
use super::{ObjectIndex, ObjectKind, ObjectRef, RelationKind};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfluencePath {
    pub target: ObjectRef,
    pub path: Vec<ObjectRef>,
    pub blend: bool,
}
#[derive(Clone, Debug, Default)]
pub struct ParameterBindings {
    pub regular: Vec<ObjectRef>,
    pub blend: Vec<ObjectRef>,
    pub indirect: zipzi_core::SharedVec<InfluencePath>,
}
impl ParameterBindings {
    pub fn direct_count(&self, index: &ObjectIndex) -> usize {
        self.regular
            .iter()
            .filter_map(|r| index.binding(r))
            .map(|b| &b.target)
            .collect::<HashSet<_>>()
            .len()
    }
    pub fn indirect_count(&self) -> usize {
        self.indirect
            .iter()
            .map(|p| &p.target)
            .collect::<HashSet<_>>()
            .len()
    }
}
impl ObjectIndex {
    pub(super) fn build_influences(&mut self, previous: Option<&ObjectIndex>) {
        let mut children: HashMap<ObjectRef, Vec<ObjectRef>> = HashMap::new();
        for e in &self.relations {
            if matches!(e.kind, RelationKind::DeformParent | RelationKind::Skinning) {
                children
                    .entry(e.target.clone())
                    .or_default()
                    .push(e.source.clone());
            } else if matches!(e.kind, RelationKind::GlueA | RelationKind::GlueB) {
                children
                    .entry(e.source.clone())
                    .or_default()
                    .push(e.target.clone());
            }
        }
        fn walk(
            children: &HashMap<ObjectRef, Vec<ObjectRef>>,
            node: &ObjectRef,
            path: &mut Vec<ObjectRef>,
            out: &mut Vec<InfluencePath>,
            blend: bool,
        ) {
            for child in children.get(node).into_iter().flatten() {
                if path.contains(child) {
                    continue;
                }
                path.push(child.clone());
                out.push(InfluencePath {
                    target: child.clone(),
                    path: path.clone(),
                    blend,
                });
                walk(children, child, path, out, blend);
                path.pop();
            }
        }
        let structure = std::sync::Arc::make_mut(&mut self.structure);
        // Sample coordinates do not affect ancestry. Keep each parameter's paths
        // while its drivers, their targets and the traversal order are unchanged.
        let previous = previous.filter(|index| index.structure.influence_children == children);
        for (id, p) in &mut structure.parameters {
            if let Some(index) = previous {
                let old = index.parameter(id);
                if old.regular == p.regular
                    && old.blend == p.blend
                    && p.regular.iter().chain(&p.blend).all(|r| {
                        index.binding(r).is_some_and(|old| {
                            old.target == self.bindings[structure.binding_slots[r]].target
                        })
                    })
                {
                    p.indirect = old.indirect.clone();
                    continue;
                }
            }
            for r in p.regular.iter().chain(&p.blend) {
                let b = &self.bindings[structure.binding_slots[r]];
                let mut path = vec![
                    ObjectRef::new(ObjectKind::Parameter, id),
                    r.clone(),
                    b.target.clone(),
                ];
                walk(&children, &b.target, &mut path, &mut p.indirect, b.blend);
            }
        }
        structure.influence_children = children;
    }
}
