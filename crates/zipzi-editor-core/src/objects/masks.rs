use super::*;

/// Mask edges can change independently of the hierarchy and motion graph.
#[derive(Clone, Debug, Default)]
pub(super) struct MaskRelations {
    pub(super) edges: Vec<Relation>,
    incoming: HashMap<ObjectRef, Vec<usize>>,
    outgoing: HashMap<ObjectRef, Vec<usize>>,
}

impl MaskRelations {
    pub(super) fn incoming(&self, object: &ObjectRef) -> impl Iterator<Item = &Relation> {
        self.incoming
            .get(object)
            .into_iter()
            .flatten()
            .map(|&i| &self.edges[i])
    }

    pub(super) fn outgoing(&self, object: &ObjectRef) -> impl Iterator<Item = &Relation> {
        self.outgoing
            .get(object)
            .into_iter()
            .flatten()
            .map(|&i| &self.edges[i])
    }
}

impl ObjectIndex {
    pub(super) fn refresh_mask_relations(&mut self, model: &Model) {
        let mut masks = MaskRelations::default();
        zipzi_sdk::dependencies::visit_mask_dependencies(model, |edge| {
            let source = ObjectRef::from(edge.source);
            let target = ObjectRef::from(edge.target);
            let position = masks.edges.len();
            masks
                .outgoing
                .entry(source.clone())
                .or_default()
                .push(position);
            masks
                .incoming
                .entry(target.clone())
                .or_default()
                .push(position);
            masks.edges.push(Relation {
                source,
                target,
                kind: RelationKind::Mask,
                detail: String::new(),
            });
        });
        self.masks = Arc::new(masks);
    }
}
