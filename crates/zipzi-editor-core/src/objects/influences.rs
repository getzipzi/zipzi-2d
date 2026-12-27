//! Direct parameter targets and transitive deformation/Glue influence paths.
use super::{ObjectIndex, ObjectRef};
use std::collections::HashSet;
use zipzi_sdk::dependencies::ParameterInfluenceIndex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfluencePath {
    pub target: ObjectRef,
    pub path: Vec<ObjectRef>,
    pub blend: bool,
}
#[derive(Clone, Debug, Default)]
pub struct ParameterBindings {
    pub truncated: bool,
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
    pub(crate) fn surface_drivers(&self, binding: &str) -> impl Iterator<Item = ObjectRef> + '_ {
        self.structure
            .influences
            .surface_drivers(binding)
            .cloned()
            .map(ObjectRef::from)
    }
    pub(super) fn build_influences(
        &mut self,
        influences: ParameterInfluenceIndex,
        previous: Option<&ObjectIndex>,
    ) {
        let structure = std::sync::Arc::make_mut(&mut self.structure);
        // Sample coordinates do not affect ancestry. Keep each parameter's paths
        // while its drivers, their targets and the traversal order are unchanged.
        let previous =
            previous.filter(|index| index.structure.influences.same_geometry(&influences));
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
                    p.truncated = old.truncated;
                    continue;
                }
            }
            let report = influences.paths(id, 0, 65_536);
            p.truncated = report.truncated;
            p.indirect = report
                .paths
                .into_iter()
                .filter(|p| p.nodes.len() > 3)
                .map(|p| {
                    let path: Vec<_> = p.nodes.into_iter().map(ObjectRef::from).collect();
                    InfluencePath {
                        target: path.last().unwrap().clone(),
                        path,
                        blend: p.blend,
                    }
                })
                .collect::<Vec<_>>()
                .into();
        }
        structure.influences = influences;
    }
}
