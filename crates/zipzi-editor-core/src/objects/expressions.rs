//! Refresh expression payloads and relation labels without rebuilding slot maps.
use super::*;
use zipzi_core::document::{ExpressionBlend, ExpressionTarget};

impl ObjectIndex {
    /// Requires unchanged identities, order and reference endpoints. Callers use
    /// the publication writes or compare the preview targets to establish that condition.
    pub(crate) fn refresh_expression(&mut self, model: &Model, id: &str) -> bool {
        let Some(expression) = model.expression(id) else {
            return false;
        };
        let owner = ObjectRef::new(ObjectKind::Expression, id);
        if !self.set_name(&owner, &expression.name) {
            return false;
        }
        let mut entries = expression
            .entries
            .iter()
            .filter(|e| e.target != ExpressionTarget::Unspecified);
        for &edge in self.structure.outgoing.get(&owner).into_iter().flatten() {
            if self.relations[edge].kind == RelationKind::ExpressionWrites {
                let Some(entry) = entries.next() else {
                    return false;
                };
                let detail = format!(
                    "{} · {:?}",
                    entry.value,
                    entry.blend.unwrap_or(ExpressionBlend::Add)
                );
                if self.relations[edge].detail != detail {
                    self.relations[edge].detail = detail;
                }
            }
        }
        entries.next().is_none()
    }
}
