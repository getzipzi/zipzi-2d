//! The preview set is scoped to one open input. A solo leaves sources on
//! other axes alone, including upstream calls needed to drive this axis.
use super::*;
use crate::{Document, DocumentId, Editor, ObjectIndex};
use anyhow::{Result, ensure};
use zipzi_contract::kernel_tasks::ClipSelectionMode;
use zipzi_core::preview::CharacterExclusions;

#[derive(Debug, Clone)]
pub struct ParameterGroup {
    pub id: TimelineRowId,
    pub name: String,
    pub properties: Vec<usize>,
    pub grids: Vec<usize>,
    pub items: Arc<[ParameterRowId]>,
}

pub(super) fn groups(
    index: &ObjectIndex,
    properties: &[ParameterPropertyRow],
    rows: &[GridRow],
) -> Arc<[ParameterGroup]> {
    let mut positions = HashMap::new();
    let mut result = Vec::new();
    let mut group = |result: &mut Vec<ParameterGroup>, target: &crate::ObjectRef| {
        let id = TimelineRowId::property_group(target);
        *positions.entry(id.clone()).or_insert_with(|| {
            result.push(ParameterGroup {
                id,
                name: index.name(target).into(),
                properties: vec![],
                grids: vec![],
                items: Arc::from([]),
            });
            result.len() - 1
        })
    };
    for (i, row) in properties.iter().enumerate() {
        let n = group(&mut result, &row.property.target);
        result[n].properties.push(i);
    }
    for (i, row) in rows.iter().enumerate() {
        let n = group(&mut result, &row.target);
        result[n].grids.push(i);
    }
    for group in &mut result {
        group.items = group
            .properties
            .iter()
            .map(|&i| properties[i].id())
            .chain(
                group
                    .grids
                    .iter()
                    .map(|&i| ParameterRowId::Grid(rows[i].binding.clone())),
            )
            .collect();
    }
    result.into()
}

#[derive(Debug)]
pub struct ParameterPreview {
    pub mode: ClipSelectionMode,
    pub items: HashSet<ParameterRowId>,
    pub bypassed: bool,
}

impl ParameterPreview {
    fn exclusions(&self, view: &ParameterTimeline) -> CharacterExclusions {
        let mut excluded = CharacterExclusions::default();
        if self.bypassed {
            return excluded;
        }
        let muted = |id: &ParameterRowId| {
            self.items.contains(id) == (self.mode == ClipSelectionMode::Exclude)
        };
        for row in view.properties.iter().filter(|r| muted(&r.id())) {
            excluded.applications.insert(row.application.clone());
        }
        for row in view
            .rows
            .iter()
            .filter(|r| muted(&ParameterRowId::Grid(r.binding.clone())))
        {
            excluded.applications.insert(row.binding.clone());
            if row.kind == ParameterGridKind::Ordinary {
                excluded.shape_targets.insert(row.target.id.clone());
                excluded
                    .applications
                    .extend(row.members.iter().map(|m| m.application.clone()));
            }
        }
        excluded
    }
}

impl Document {
    pub fn parameter_preview(&self) -> Option<&ParameterPreview> {
        self.parameter_timeline.as_ref()?.preview.as_ref()
    }

    pub(crate) fn clear_parameter_preview(&mut self) {
        if self
            .parameter_timeline
            .as_mut()
            .and_then(|a| a.preview.take())
            .is_some()
        {
            self.replace_character_exclusions(Default::default());
        }
    }

    pub(crate) fn reconcile_parameter_preview_rows(&mut self) {
        if self.parameter_preview().is_none() {
            return;
        }
        if let Some(view) = self.parameter_timeline() {
            let preview = self
                .parameter_timeline
                .as_mut()
                .unwrap()
                .preview
                .as_mut()
                .unwrap();
            let current: HashSet<_> = view.groups.iter().flat_map(|g| g.items.iter()).collect();
            preview.items.retain(|id| current.contains(id));
            if !preview.items.is_empty() {
                let exclusions = preview.exclusions(&view);
                self.replace_character_exclusions(exclusions);
                return;
            }
        }
        self.clear_parameter_preview();
    }
}

impl Editor {
    fn change_parameter_preview(
        &mut self,
        doc: DocumentId,
        change: impl FnOnce(&ParameterTimeline, &mut Option<ParameterPreview>) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.active_id() == Some(doc)
                && self.edit_target() == EditTarget::Character
                && !self.editing_input_active()
                && !self.viewport_interaction_active(),
            "Choose a parameter axis and finish the current gesture"
        );
        let session = self.active_session_mut().unwrap();
        let document = &mut session.document;
        let view = document
            .parameter_timeline()
            .ok_or_else(|| anyhow::anyhow!("Missing parameter axis"))?;
        let preview = &mut document.parameter_timeline.as_mut().unwrap().preview;
        change(&view, preview)?;
        let exclusions = preview
            .as_ref()
            .map(|p| p.exclusions(&view))
            .unwrap_or_default();
        document.replace_character_exclusions(exclusions);
        session.invalidate_scene();
        Ok(())
    }

    pub fn toggle_parameter_items(
        &mut self,
        doc: DocumentId,
        source: ParameterTimelineSource,
        mode: ClipSelectionMode,
        items: &[ParameterRowId],
    ) -> Result<()> {
        self.change_parameter_preview(doc, |view, selection| {
            let current: HashSet<_> = view.groups.iter().flat_map(|g| g.items.iter()).collect();
            ensure!(
                view.source() == source
                    && !items.is_empty()
                    && items.iter().all(|item| current.contains(item)),
                "The parameter rows changed"
            );
            let mut selected = selection
                .take()
                .filter(|p| p.mode == mode)
                .map(|p| p.items)
                .unwrap_or_default();
            if items.iter().all(|item| selected.contains(item)) {
                for item in items {
                    selected.remove(item);
                }
            } else {
                selected.extend(items.iter().cloned());
            }
            *selection = (!selected.is_empty()).then_some(ParameterPreview {
                mode,
                items: selected,
                bypassed: false,
            });
            Ok(())
        })
    }

    pub fn toggle_parameter_comparison(&mut self, doc: DocumentId) -> Result<()> {
        self.change_parameter_preview(doc, |_, selection| {
            if let Some(preview) = selection {
                preview.bypassed = !preview.bypassed;
            }
            Ok(())
        })
    }

    pub fn clear_parameter_selection_preview(&mut self, doc: DocumentId) -> Result<()> {
        self.change_parameter_preview(doc, |_, selection| {
            *selection = None;
            Ok(())
        })
    }
}
