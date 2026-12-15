use super::{RecordChange, RecordDomain, RecordWrite};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

/// Directory and order detach separately. Reading/deleting never clones payloads.
#[derive(Debug, Clone)]
pub(super) struct Records<T, Cache = ()> {
    pub(super) cache: Cache,
    values: Arc<HashMap<String, Arc<T>>>,
    order: Arc<Vec<String>>,
}

impl<T, Cache: Default> Default for Records<T, Cache> {
    fn default() -> Self {
        Self {
            cache: Cache::default(),
            values: Arc::default(),
            order: Arc::default(),
        }
    }
}

impl<T, Cache: Default> Records<T, Cache> {
    pub fn shared_map(&self) -> &HashMap<String, Arc<T>> {
        &self.values
    }
    pub fn order_vec(&self) -> &Vec<String> {
        &self.order
    }
    pub(super) fn shares_order(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.order, &other.order)
    }
    pub(super) fn shares_values(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.values, &other.values)
    }
    pub fn set_order(&mut self, order: Vec<String>) -> Result<(), crate::Status> {
        if order.len() != self.values.len()
            || order.iter().collect::<BTreeSet<_>>().len() != order.len()
            || order.iter().any(|id| !self.values.contains_key(id))
        {
            return Err(crate::Status::error(
                "INVALID_ORDER",
                "Order must contain every object exactly once",
            ));
        }
        self.order = Arc::new(order);
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<&T> {
        self.values.get(id).map(Arc::as_ref)
    }
    pub fn ordered(&self) -> impl Iterator<Item = &T> {
        self.order
            .iter()
            .map(|id| self.get(id).expect("ordered record"))
    }

    pub fn order(&self) -> &[String] {
        &self.order
    }
    // The derived index belongs to the values, independent of their display order.
    fn values_mut(&mut self) -> &mut HashMap<String, Arc<T>> {
        self.cache = Cache::default();
        Arc::make_mut(&mut self.values)
    }

    /// Transform an admitted value without detaching or changing its order.
    pub(super) fn transform(&mut self, id: &str, transform: impl FnOnce(T) -> T)
    where
        T: Clone,
    {
        // A storage conversion preserves all admitted identities, including
        // any cached motion child ID set computed during validation.
        let values = Arc::make_mut(&mut self.values);
        let (id, old) = values.remove_entry(id).expect("admitted record");
        values.insert(id, Arc::new(transform(Arc::unwrap_or_clone(old))));
    }

    pub fn insert(&mut self, id: String, value: T) {
        if !self.values.contains_key(&id) {
            Arc::make_mut(&mut self.order).push(id.clone());
        }
        self.values_mut().insert(id, Arc::new(value));
    }
    pub fn remove_many(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let values = self.values_mut();
        for id in ids {
            values.remove(id);
        }
        let values = &self.values;
        Arc::make_mut(&mut self.order).retain(|id| values.contains_key(id));
    }

    pub fn remove(&mut self, id: &str) {
        self.values_mut().remove(id);
        Arc::make_mut(&mut self.order).retain(|entry| entry != id);
    }
}

impl<T: PartialEq, Cache: Default> Records<T, Cache> {
    pub fn replace_all(
        &mut self,
        records: Vec<(String, T)>,
        touched: &mut BTreeSet<String>,
    ) -> Result<(), crate::Status> {
        let ids: std::collections::HashSet<_> = records.iter().map(|(id, _)| id.as_str()).collect();
        if ids.len() != records.len() {
            return Err(crate::Status::error(
                "DUPLICATE_ID",
                "Repeated record identity",
            ));
        }
        let removed: Vec<_> = self
            .order
            .iter()
            .filter(|id| !ids.contains(id.as_str()))
            .cloned()
            .collect();
        self.remove_many(&removed);
        touched.extend(removed);
        let mut order = Vec::with_capacity(records.len());
        for (id, value) in records {
            if self.get(&id) != Some(&value) {
                touched.insert(id.clone());
                self.insert(id.clone(), value);
            }
            order.push(id);
        }
        if self.order.as_slice() != order {
            // Records::finish uses the touched set to detect order-only changes.
            touched.extend(order.iter().cloned());
            self.set_order(order)?;
        }
        Ok(())
    }

    pub fn finish(
        &mut self,
        base: &Self,
        touched: BTreeSet<String>,
        domain: RecordDomain,
        writes: &mut Vec<RecordWrite>,
    ) -> bool {
        if touched.is_empty() {
            return false;
        }
        // Reordering only detaches the order vector. The shared directory
        // already proves that every record is unchanged.
        if !Arc::ptr_eq(&self.values, &base.values) {
            let start = writes.len();
            for id in touched {
                let before = base.get(&id);
                let after = self.get(&id);
                let change = match (before, after) {
                    (None, Some(_)) => Some(RecordChange::Created),
                    (Some(_), None) => Some(RecordChange::Deleted),
                    (Some(before), Some(after)) if std::ptr::eq(before, after) => continue,
                    (Some(before), Some(after)) if before != after => Some(RecordChange::Replaced),
                    _ => None,
                };
                if let Some(change) = change {
                    writes.push(RecordWrite { domain, id, change });
                } else if let Some(original) = base.values.get(&id) {
                    // Reverted records recover their original sharing even when
                    // another record in this batch has a net change.
                    Arc::make_mut(&mut self.values).insert(id, original.clone());
                }
            }
            if writes.len() == start {
                self.values = base.values.clone();
            }
        }
        let order_changed = !Arc::ptr_eq(&self.order, &base.order) && self.order != base.order;
        if !order_changed {
            self.order = base.order.clone();
        }
        order_changed
    }
}

impl<T: Clone, Cache: Default> Records<T, Cache> {
    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut T> {
        self.values_mut().get_mut(id).map(Arc::make_mut)
    }
}

// Content stores a distinct Records<T, Cache> type for each domain. Dispatch
// operations that need the typed collection through one exhaustive mapping.
macro_rules! with_record_field {
    ($domain:expr, $visit:ident) => {
        match $domain {
            RecordDomain::Asset => $visit!(assets),
            RecordDomain::Parameter => $visit!(character_inputs),
            RecordDomain::Part => $visit!(parts),
            RecordDomain::Transform => $visit!(transforms),
            RecordDomain::Mesh => $visit!(meshes),
            RecordDomain::Binding => $visit!(bindings),
            RecordDomain::SceneBinding => $visit!(scene_bindings),
            RecordDomain::BlendKeyTable => $visit!(blend_key_tables),
            RecordDomain::BlendConstraint => $visit!(blend_constraints),
            RecordDomain::BlendBinding => $visit!(blend_bindings),
            RecordDomain::Glue => $visit!(glues),
            RecordDomain::Offscreen => $visit!(offscreens),
            RecordDomain::Expression => $visit!(expressions),
            RecordDomain::Motion => $visit!(motions),
            RecordDomain::Bone => $visit!(bones),
            RecordDomain::Slot => $visit!(slots),
            RecordDomain::Skin => $visit!(skins),
            RecordDomain::SkeletalConstraint => $visit!(skeletal_constraints),
            RecordDomain::DrawingGroup => $visit!(drawing_groups),
        }
    };
}
pub(super) use with_record_field;
