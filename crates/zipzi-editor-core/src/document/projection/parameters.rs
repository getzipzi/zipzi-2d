//! Project actual character sources once. Selection and filtering never
//! rebuild the graph or infer an editable row from a merged position.
use super::*;
use crate::{ObjectIndex, ObjectKind as K, ObjectRef, ParameterRowId};
use std::collections::{BTreeMap, HashSet, VecDeque};
use zipzi_core::{OffscreenLookup, state::DocumentState};

mod functions;
mod influences;

type Visuals = HashMap<String, ParameterVisual>;

#[derive(Default)]
pub(in crate::document) struct ParameterVisualCache {
    content: Option<ContentId>,
    index: SourceIndex,
    selected: Option<(Scope, Arc<Visuals>)>,
}

#[derive(Default, PartialEq, Eq)]
struct Scope {
    objects: Vec<ObjectRef>,
    rows: Vec<ParameterRowId>,
    filter: crate::ParameterRowFilter,
}

impl crate::Editor {
    /// Only explicit, current character-row selections narrow model keys.
    /// This is also the panel's invalidation input when the object is unchanged.
    pub fn parameter_row_scope(&self) -> (&[ParameterRowId], crate::ParameterRowFilter) {
        let Some(doc) = self.document() else {
            return (&[], Default::default());
        };
        if self.editing_context() == Some(crate::EditingContext::Animation) {
            return (&[], Default::default());
        }
        let rows = doc.explicit_parameter_rows();
        if rows.is_empty() {
            return (&[], Default::default());
        }
        (
            rows,
            self.function_view_state()
                .map(|s| s.parameter_filter())
                .unwrap_or_default(),
        )
    }

    pub fn workspace_parameter_visuals(&self) -> Option<Arc<Visuals>> {
        let (rows, filter) = self.parameter_row_scope();
        Some(
            self.document()?
                .project_parameters(self.workspace_selection(), rows, filter),
        )
    }
}

impl Document {
    pub fn parameter_visuals(&self) -> Arc<Visuals> {
        self.project_parameters(
            &self.context().selections,
            self.explicit_parameter_rows(),
            Default::default(),
        )
    }

    pub fn parameter_visuals_for_targets(&self, objects: &[ObjectRef]) -> Arc<Visuals> {
        self.project_parameters(objects, &[], Default::default())
    }

    /// Follow the same directed writes used for indirect parameter highlights.
    pub(crate) fn downstream_objects(&self, mut pending: Vec<ObjectRef>) -> HashSet<ObjectRef> {
        self.parameter_visuals_for_targets(&[]);
        let cache = self.projections.parameter_visuals.lock().unwrap();
        let mut seen = HashSet::new();
        while let Some(target) = pending.pop() {
            if !seen.insert(target.clone()) {
                continue;
            }
            if let Some(children) = cache.index.downstream.get(&target) {
                pending.extend(children.iter().cloned());
            }
        }
        seen
    }

    fn project_parameters(
        &self,
        objects: &[ObjectRef],
        rows: &[ParameterRowId],
        filter: crate::ParameterRowFilter,
    ) -> Arc<Visuals> {
        // Pose previews do not change the authored connections or samples.
        let view = self.committed_view();
        let model = view.model();
        let mut cache = self.projections.parameter_visuals.lock().unwrap();
        if cache.content != Some(model.content_id()) {
            cache.index = SourceIndex::build(model, &view.object_index());
            cache.content = Some(model.content_id());
            cache.selected = None;
        }
        // Explicit rows refine an object selection. Clearing the workspace
        // must also clear highlights, even if the tab remembers its rows.
        if objects.is_empty() {
            return cache.index.base.clone();
        }
        if let Some((scope, result)) = &cache.selected
            && scope.objects == objects
            && scope.rows == rows
            && scope.filter == filter
        {
            return result.clone();
        }
        let visible;
        let selected = if !rows.is_empty() && filter.active() {
            visible = self
                .parameter_timeline()
                .map_or_else(Vec::new, |view| view.visible_selected_ids(&filter));
            visible.as_slice()
        } else {
            rows
        };
        let scope = Scope {
            objects: objects.to_vec(),
            rows: rows.to_vec(),
            filter,
        };
        let result = cache.index.select(objects, selected);
        cache.selected = Some((scope, result.clone()));
        result
    }
}

#[derive(Default)]
struct SourceIndex {
    downstream: HashMap<ObjectRef, Vec<ObjectRef>>,
    base: Arc<Visuals>,
    sources: Vec<Source>,
    axes: HashMap<String, Axis>,
}

struct Source {
    target: ObjectRef,
    aliases: Vec<ObjectRef>,
    row: Option<ParameterRowId>,
    outputs: Vec<ObjectRef>,
}

#[derive(Default)]
struct Axis {
    direct: Vec<usize>,
    // An expression on a value or weight may affect just one row of a
    // target, without contributing any keys to that row's local axes.
    computed_rows: Vec<usize>,
    // Target -> closest directly driven object. Keep one shortest path
    // per target; enumerating all paths can be exponential on shared rigs.
    indirect: HashMap<ObjectRef, ObjectRef>,
}

#[derive(Default)]
struct Builder {
    visuals: Visuals,
    positions: HashMap<String, HashMap<u32, usize>>,
    sources: Vec<Source>,
    axes: HashMap<String, Axis>,
    downstream: HashMap<ObjectRef, Vec<ObjectRef>>,
    computed: HashMap<String, Vec<ObjectRef>>,
}

impl SourceIndex {
    fn build(model: &DocumentState, objects: &ObjectIndex) -> Self {
        let mut b = Builder::default();
        for id in model.parameter_order() {
            if let Some(p) = model.parameter(id) {
                b.visuals.insert(
                    id.clone(),
                    ParameterVisual {
                        kind: p.kind,
                        repeat: p.repeat,
                        ..Default::default()
                    },
                );
            }
        }
        // One object can have several independently wired tables. Use the
        // domain application's ID for both the binding and its forwarded columns.
        use zipzi_core::function::{CHARACTER_INSTANCE, Target};
        let wired = model
            .function_applications(CHARACTER_INSTANCE)
            .filter_map(|app| match &app.target {
                Target::MeshDomain { .. } | Target::ShapeDomain { .. } => {
                    Some((app.id.as_str(), app.output_id.as_str()))
                }
                _ => None,
            })
            .collect::<HashMap<_, _>>();
        b.bindings(model, objects, &wired);
        b.functions(model, objects, &wired);
        b.influences(model, objects);
        for (id, axis) in &mut b.axes {
            let visual = b.visuals.get_mut(id).unwrap();
            let mut targets = HashSet::new();
            for &i in &axis.direct {
                targets.insert(&b.sources[i].target);
            }
            visual.direct_count = targets.len();
            visual.indirect_count = axis.indirect.len();
            visual.function_sources.retain(|s| !s.values.is_empty());
            visual
                .function_sources
                .sort_by(|a, b| a.label.cmp(&b.label));
            for source in &mut visual.function_sources {
                source.values.sort_by(f32::total_cmp);
            }
            visual.keys.sort_by(|a, b| a.value.total_cmp(&b.value));
            for key in &mut visual.keys {
                key.targets.sort();
                key.targets.dedup();
            }
        }
        Self {
            base: Arc::new(b.visuals),
            downstream: b.downstream,
            sources: b.sources,
            axes: b.axes,
        }
    }

    fn select(&self, objects: &[ObjectRef], rows: &[ParameterRowId]) -> Arc<Visuals> {
        let rows = rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r, i))
            .collect::<HashMap<_, _>>();
        // Coverage is a set. Reordering the selection can change the link
        // destination (primary object), but never the identity of a sample.
        let mut ordered = objects.iter().collect::<Vec<_>>();
        ordered.sort_unstable();
        let targets = ordered
            .into_iter()
            .enumerate()
            .map(|(i, r)| (r, i))
            .collect::<HashMap<_, _>>();
        // Undo or a source disconnection can invalidate the active row.
        let rows = if !rows.is_empty()
            && self
                .sources
                .iter()
                .any(|s| s.row.as_ref().is_some_and(|r| rows.contains_key(r)))
        {
            rows
        } else {
            HashMap::new()
        };
        let matches = self
            .sources
            .iter()
            .map(|s| {
                if !rows.is_empty() {
                    return s.row.as_ref().and_then(|r| rows.get(r)).copied();
                }
                std::iter::once(&s.target)
                    .chain(&s.aliases)
                    .find_map(|t| targets.get(t).copied())
            })
            .collect::<Vec<_>>();
        // P → Q → selected row is an indirect match for P. Restrict
        // traversal to this row's inputs, never the entire owning object.
        let mut inputs = Vec::new();
        if !rows.is_empty() {
            for (id, axis) in &self.axes {
                if axis
                    .direct
                    .iter()
                    .chain(&axis.computed_rows)
                    .any(|&i| matches[i].is_some())
                {
                    inputs.push(ObjectRef::new(K::Parameter, id));
                }
            }
            inputs.sort();
        }
        let mut result = self.base.as_ref().clone();
        for (id, visual) in &mut result {
            visual.selection_size = if rows.is_empty() {
                targets.len()
            } else {
                rows.len()
            };
            let Some(axis) = self.axes.get(id) else {
                continue;
            };
            visual.directly_related = axis.direct.iter().any(|&i| matches[i].is_some());
            if rows.is_empty() {
                visual.indirect_source = objects
                    .iter()
                    .rev()
                    .find_map(|t| axis.indirect.get(t))
                    .cloned();
            } else {
                visual.indirect_source = axis
                    .direct
                    .iter()
                    .map(|&i| &self.sources[i].target)
                    .find(|t| inputs.contains(t))
                    .or_else(|| inputs.iter().find_map(|t| axis.indirect.get(t)))
                    .cloned()
                    .or_else(|| {
                        axis.computed_rows
                            .iter()
                            .any(|&i| matches[i].is_some())
                            .then(|| ObjectRef::new(K::Parameter, id))
                    });
            }
            let mut covered = HashSet::new();
            for key in &mut visual.keys {
                covered.clear();
                for sample in &mut key.samples {
                    sample.selected = matches[sample.source];
                    covered.extend(sample.selected);
                }
                key.selected = !covered.is_empty();
                key.partial = key.selected && covered.len() < visual.selection_size;
            }
        }
        Arc::new(result)
    }
}

impl ParameterVisual {
    /// Intersect occurrences before merging positions. In particular, two
    /// independent properties on one object cannot create a joint point.
    pub fn joint_keys(&self, vertical: &Self) -> Vec<ParameterGridPoint> {
        let mut columns = HashMap::new();
        for (x, key) in self.keys.iter().enumerate() {
            for sample in &key.samples {
                columns
                    .entry(sample.source)
                    .or_insert_with(Vec::new)
                    .push(x);
            }
        }
        let mut points = BTreeMap::new();
        for (y, key) in vertical.keys.iter().enumerate() {
            for sample in &key.samples {
                for &x in columns.get(&sample.source).into_iter().flatten() {
                    points
                        .entry((x, y))
                        .or_insert_with(HashSet::new)
                        .extend(sample.selected);
                }
            }
        }
        points
            .into_iter()
            .map(|((x, y), hits)| ParameterGridPoint {
                x: self.keys[x].value,
                y: vertical.keys[y].value,
                selected: !hits.is_empty(),
                partial: !hits.is_empty() && hits.len() < self.selection_size,
            })
            .collect()
    }
}

impl Builder {
    fn source(&mut self, target: ObjectRef, row: Option<ParameterRowId>) -> usize {
        let id = self.sources.len();
        self.sources.push(Source {
            target,
            row,
            aliases: vec![],
            outputs: vec![],
        });
        id
    }

    fn axis(
        &mut self,
        source: usize,
        id: &str,
        values: impl IntoIterator<Item = f32>,
        label: &str,
        base: Option<f32>,
    ) {
        let Some(visual) = self.visuals.get_mut(id) else {
            return;
        };
        let axis = self.axes.entry(id.into()).or_default();
        if axis.direct.last() != Some(&source) {
            axis.direct.push(source);
        }
        let target = &self.sources[source].target;
        let positions = self.positions.entry(id.into()).or_default();
        for value in values {
            // Equality is exact, with a single coordinate for both signs of zero.
            let bits = if value == 0. { 0 } else { value.to_bits() };
            let index = *positions.entry(bits).or_insert_with(|| {
                visual.keys.push(ParameterKey {
                    value,
                    selected: false,
                    partial: false,
                    targets: vec![],
                    base: false,
                    properties: vec![],
                    samples: vec![],
                });
                visual.keys.len() - 1
            });
            let key = &mut visual.keys[index];
            if key.targets.last() != Some(target) {
                key.targets.push(target.clone());
            }
            key.base |= base == Some(value);
            key.samples.push(ParameterSample {
                source,
                selected: None,
            });
            if !label.is_empty() && !key.properties.iter().any(|p| p == label) {
                key.properties.push(label.into());
            }
        }
    }

    fn bindings(
        &mut self,
        model: &DocumentState,
        objects: &ObjectIndex,
        wired: &HashMap<&str, &str>,
    ) {
        for binding in objects.bindings.iter() {
            let id = &binding.reference.id;
            let target = &binding.target;
            let name = objects.name(target);
            if binding.blend {
                let Some(blend) = model.blend_binding(id) else {
                    continue;
                };
                if let Some(t) = model.blend_key_table(&blend.key_table_id) {
                    let source = self.source(target.clone(), None);
                    self.sources[source]
                        .aliases
                        .push(ObjectRef::new(K::BlendKeyTable, &blend.key_table_id));
                    self.axis(
                        source,
                        &t.parameter_id,
                        t.keys.iter().copied(),
                        &format!("{name} · BlendShape"),
                        t.keys.get(t.base_key_idx).copied(),
                    );
                }
                for cid in &blend.constraint_ids {
                    if let Some(c) = model.blend_constraint(cid) {
                        let source = self.source(target.clone(), None);
                        self.sources[source]
                            .aliases
                            .push(ObjectRef::new(K::BlendConstraint, cid));
                        self.axis(
                            source,
                            &c.parameter_id,
                            c.keys.iter().copied(),
                            &format!("{name} · BlendShape · Weight"),
                            None,
                        );
                    }
                }
                continue;
            }
            if wired.contains_key(id.as_str()) {
                continue;
            }
            let source = self.source(target.clone(), Some(ParameterRowId::Grid(id.clone())));
            for a in binding.axes.iter() {
                self.axis(source, &a.parameter_id, a.keys.iter().copied(), name, None);
            }
            if target.kind == K::Part
                && let Some(os) = model.offscreen_for_part(&target.id)
            {
                // A neutral slot has no authored appearance. Give each mapped
                // cell its own occurrence to avoid completing a sparse grid.
                let layout = zipzi_core::function::GridLayout::new(&binding.axes[..]);
                let count = layout.row_count().unwrap_or(0);
                if count > 0
                    && os.part_keyform_indices.len() == count
                    && os.part_keyform_indices.iter().all(|&i| i >= 0)
                {
                    let source = self.source(ObjectRef::new(K::Offscreen, &os.id), None);
                    for a in layout.active() {
                        self.axis(
                            source,
                            &a.parameter_id,
                            a.keys.iter().copied(),
                            &os.name,
                            None,
                        );
                    }
                    continue;
                }
                for cell in 0..count {
                    if os.keyform_index(cell, Some(count)).ok().flatten().is_none() {
                        continue;
                    }
                    let source = self.source(ObjectRef::new(K::Offscreen, &os.id), None);
                    for (a, s) in layout.coordinates(cell).into_iter().flatten() {
                        self.axis(source, &a.parameter_id, [s.value], &os.name, None);
                    }
                }
            }
        }
    }
}
