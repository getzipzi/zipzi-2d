//! Cached list projection and folding. Rendering only constructs visible controls.
use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Row {
    MapDiscrete(String),
    Driver(ObjectRef, String),
    TextureAction {
        object: ObjectRef,
        control: crate::authoring::texture::Control,
        label: SharedString,
    },
    BindingAction {
        object: ObjectRef,
        control: crate::authoring::binding::Control,
        label: SharedString,
    },
    BindingNavigate {
        object: ObjectRef,
        label: SharedString,
    },
    Group {
        key: String,
        label: String,
        collapsed: bool,
    },
    Array {
        key: String,
        label: String,
        count: usize,
        collapsed: bool,
    },
    Value {
        field: String,
        array_key: Option<String>,
        label: String,
        item_index: Option<usize>,
        value: String,
    },
    Field(PropertyKey),
    Navigation,
    Rig(super::slot_skin::RigRow),
    Constraint(super::constraint::ConstraintRow),
    WarpGrid,
    WarpBezierGrid,
    WarpShapeActions,
    DeformerOriginal,
    AnimationActions(ObjectRef),
    BusinessActions(ObjectRef),
    GlueActions(ObjectRef),
    GlueFollow(ObjectRef),
    Detail(properties::DetailRow),
}
impl Row {
    fn same_layout(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Value { field: a, .. }, Self::Value { field: b, .. }) => a == b,
            _ => self == other,
        }
    }
}

#[derive(PartialEq)]
pub(super) struct RowProjectionKey {
    restricting_warp: Option<String>,
    texture_revision: Option<u64>,
    texture_loading: bool,
    binding_revision: Option<u64>,
    target: InspectorTarget,
    revision: u64,
    details: Option<properties::DetailKey>,
    motion_details: Option<zipzi_editor_core::TimelineCandidateIdentity>,
    locale: String,
    fields: Vec<PropertyKey>,
    navigation: bool,
    pub(super) focused_field: Option<PropertyKey>,
    folds: u64,
    row_height: Pixels,
    editable: bool,
}

#[derive(PartialEq)]
pub(super) struct ReadonlyKey {
    document: DocumentId,
    object: ObjectRef,
    revision: u64,
    motion: Option<zipzi_editor_core::TimelineCandidateIdentity>,
    locale: String,
}

impl PropertiesPanel {
    pub(super) fn sync_rows(
        &mut self,
        editor: &zipzi_editor_core::Editor,
        document: DocumentId,
        doc: &zipzi_editor_core::Document,
        cx: &App,
    ) {
        let Some(target) = self.target.as_ref() else {
            return;
        };
        use properties::InspectorRows as R;
        let adapter = properties::provider(target.object.kind);
        let role = adapter.rows;
        let focused_field = target.focused_motion_field(editor);
        let locate_field = focused_field.is_some()
            && self.rows_key.as_ref().is_none_or(|k| {
                k.focused_field != focused_field || k.target.object != target.object
            });
        if locate_field
            && let Some(section) = focused_field
                .and_then(|key| self.definition.field(key))
                .and_then(|f| f.section)
        {
            self.collapsed.remove(section);
        }
        let details_expanded = !self.collapsed.contains("$details");
        let motion_details = (details_expanded && role == R::MotionDetails)
            .then(|| editor.timeline_edit().map(|edit| edit.identity))
            .flatten();
        let texture_loading = role == R::Texture
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).texture_loading(&target.object.id));
        let restricting_warp = (target.object.kind == zipzi_editor_core::ObjectKind::Bone)
            .then(|| {
                let state = doc.skeletal_document();
                state.restricting_warp(&target.object.id).map(|w| {
                    if w.name.is_empty() {
                        w.id.clone()
                    } else {
                        w.name.clone()
                    }
                })
            })
            .flatten();
        let key = RowProjectionKey {
            restricting_warp: restricting_warp.clone(),
            focused_field,
            texture_revision: (role == R::Texture).then(|| doc.model_generation()),
            texture_loading,
            binding_revision: (target.context == zipzi_editor_core::EditingContext::Modeling
                && role.uses_model_revision())
            .then(|| doc.model_generation()),
            target: target.clone(),
            revision: if details_expanded
                || self.definition.navigation.is_some()
                || role == R::Constraint
            {
                doc.properties_revision()
            } else {
                0
            },
            details: details_expanded
                .then(|| properties::Details::key(editor, Some(target)))
                .flatten(),
            motion_details,
            locale: rust_i18n::locale().to_string(),
            fields: self
                .definition
                .fields()
                .filter(|spec| self.form.fields.contains_key(&spec.binding.key))
                .map(|spec| spec.binding.key)
                .collect(),
            navigation: self.definition.navigation.is_some(),
            folds: self.fold_revision,
            row_height: compact::scaled(compact::ROW + compact::GAP, cx),
            editable: target.editable(editor),
        };
        if self.rows_key.as_ref() == Some(&key) {
            return;
        }
        self.rows_key = Some(key);
        #[cfg(test)]
        {
            self.projection_builds += 1;
        }
        let view = motion_details
            .and_then(|_| editor.timeline_document_view())
            .unwrap_or_else(|| doc.view());
        let index = view.object_index();
        let inspected = self.target.as_ref().unwrap().object.clone();
        let mut rows = Vec::new();
        if let Some(name) = restricting_warp {
            rows.push(Row::Value {
                field: "bone-restriction".into(),
                array_key: None,
                item_index: None,
                label: t!("skeletal.restricted_bone").into_owned(),
                value: t!("skeletal.restricted_bone_reason", name = name).into_owned(),
            });
        }
        if target.context == zipzi_editor_core::EditingContext::Modeling
            && target.timeline().is_none()
            && view.model().slot(&inspected.id).is_some()
        {
            rows.push(Row::MapDiscrete(inspected.id.clone()));
        }
        if target.motion_object() && role == R::Deformer {
            let drivers = index
                .bindings
                .iter()
                .filter(|b| b.target == inspected)
                .flat_map(|b| &b.axes)
                .map(|a| a.parameter_id.as_str())
                .filter(|id| !id.is_empty())
                .collect::<std::collections::BTreeSet<_>>();
            for id in drivers {
                let object = ObjectRef::new(zipzi_editor_core::ObjectKind::Parameter, id);
                rows.push(Row::Driver(object.clone(), index.name(&object).to_owned()));
            }
        }
        if role == R::Glue {
            rows.push(Row::GlueActions(target.object.clone()));
            rows.push(Row::GlueFollow(target.object.clone()));
        }
        if target.timeline().is_none()
            && matches!(
                target.context,
                zipzi_editor_core::EditingContext::Modeling
                    | zipzi_editor_core::EditingContext::Animation
            )
        {
            use super::slot_skin::RigRow;
            match role {
                R::Slot => {
                    rows.push(Row::Rig(RigRow::Color(inspected.id.clone())));
                    rows.push(Row::Rig(RigRow::DarkColor(inspected.id.clone())));
                }
                R::Skin if target.context == zipzi_editor_core::EditingContext::Modeling => {
                    rows.extend(RigRow::skin_rows(
                        &doc.skeletal_document(),
                        &inspected.id,
                        self.collapsed
                            .contains(super::slot_skin::OTHER_PLACEHOLDERS),
                    ));
                }
                _ => {}
            }
        }
        rows.extend(super::binding::rows(doc, target));
        if role == R::Texture {
            rows.extend(super::texture::rows(doc, target, texture_loading));
        }
        if target.timeline().is_none() {
            match role {
                R::Expression => rows.push(Row::AnimationActions(target.object.clone())),
                R::Business => rows.push(Row::BusinessActions(target.object.clone())),
                _ => {}
            }
        }
        let mut section = None;
        let mut entity = None;
        let mut section_collapsed = false;
        for spec in &self.definition.fields {
            if !self.form.fields.contains_key(&spec.binding.key)
                || (target.context == zipzi_editor_core::EditingContext::Modeling
                    && role == R::Deformer
                    && spec.section.is_some()
                    && spec.binding.value_type != zipzi_editor_core::PropertyType::DisplayColor)
            {
                continue;
            }
            let next_entity = spec.binding.key.entity_id();
            if spec.section != section || next_entity != entity {
                section_collapsed = false;
                if let Some(label) = spec.section {
                    let key = next_entity
                        .as_ref()
                        .map_or_else(|| label.to_owned(), |id| format!("{label}-{id}"));
                    section_collapsed = self.collapsed.contains(&key);
                    rows.push(Row::Group {
                        key,
                        label: t!(label).into_owned(),
                        collapsed: section_collapsed,
                    });
                }
                if !section_collapsed
                    && spec.binding.key.object_kind()
                        == zipzi_editor_core::ObjectKind::ExpressionEntry
                {
                    if let Some(id) = &next_entity {
                        rows.push(Row::AnimationActions(ObjectRef::new(
                            zipzi_editor_core::ObjectKind::ExpressionEntry,
                            id,
                        )));
                    }
                }
                section = spec.section;
                entity = next_entity;
            }
            if section_collapsed {
                continue;
            }
            if spec.binding.key == zipzi_editor_core::property::constraint::FROM.key.at(0)
                && target.context == zipzi_editor_core::EditingContext::Modeling
            {
                rows.push(Row::Constraint(super::constraint::ConstraintRow::Mappings));
            }
            if spec.binding.key == zipzi_editor_core::property::bone::ORIGINAL_AUTO.key
                && target.context == zipzi_editor_core::EditingContext::Modeling
            {
                rows.push(Row::DeformerOriginal);
            }
            rows.push(Row::Field(spec.binding.key));
            if spec.binding.key == zipzi_editor_core::property::SKELETAL_CONSTRAINT_NAME.key
                && target.context == zipzi_editor_core::EditingContext::Modeling
                && let Some(record) = doc.skeletal_document().skeletal_constraint(&inspected.id)
            {
                rows.extend(
                    super::constraint::ConstraintRow::rows(record)
                        .into_iter()
                        .map(Row::Constraint),
                );
            }
            if let Some(status) =
                properties::animation::registration_status(doc, target, spec.binding.key)
            {
                rows.push(Row::Detail(status));
            }
        }
        if role == R::Constraint && target.timeline().is_none() {
            rows.extend(
                properties::constraint_details(doc, &inspected.id)
                    .into_iter()
                    .map(Row::Detail),
            );
        }
        if role == R::Deformer {
            rows.extend(self.deformer_rows(doc));
        }
        if !target.has_object_details() {
            rows.extend(
                properties::selection_details(target, editor)
                    .into_iter()
                    .map(Row::Detail),
            );
        }
        if self.definition.navigation.is_some() {
            rows.push(Row::Navigation);
        }
        let collapsed = self.collapsed.contains("$details");
        if target.has_object_details() {
            rows.push(Row::Group {
                key: "$details".into(),
                label: t!("properties.details").into_owned(),
                collapsed,
            });
        }
        if !collapsed && target.has_object_details() {
            rows.extend(
                self.details
                    .rows(editor, Some(target))
                    .iter()
                    .cloned()
                    .map(Row::Detail),
            );
            let key = ReadonlyKey {
                document,
                object: inspected.clone(),
                revision: doc.properties_revision(),
                motion: motion_details,
                locale: rust_i18n::locale().to_string(),
            };
            if self.readonly_key.as_ref() != Some(&key) {
                let details = view.object_details_json(&inspected).unwrap_or_default();
                let fields: Vec<_> = crate::panels::document_panel::property_rows(&details)
                    .into_iter()
                    .filter(|(field, _)| {
                        (adapter.show_readonly)(field)
                            && !self
                                .definition
                                .fields()
                                .any(|spec| spec.binding.path == field)
                    })
                    .collect();
                let diagnostic = index
                    .get(&inspected)
                    .and_then(|info| info.diagnostic.clone());
                self.readonly_rows = build_readonly_rows(fields, diagnostic).into();
                self.readonly_key = Some(key);
                self.readonly_builds += 1;
            }
            for row in self.readonly_rows.iter() {
                match row {
                    Row::Array {
                        key, label, count, ..
                    } => {
                        let collapsed = self.collapsed.contains(&format!("$array:{key}"));
                        rows.push(Row::Array {
                            key: key.clone(),
                            label: label.clone(),
                            count: *count,
                            collapsed,
                        });
                    }
                    Row::Value { array_key, .. } => {
                        if array_key
                            .as_ref()
                            .is_none_or(|key| !self.collapsed.contains(&format!("$array:{key}")))
                        {
                            rows.push(row.clone());
                        }
                    }
                    _ => rows.push(row.clone()),
                }
            }
        }
        let key = target.clone();
        let changed = self.rows.as_ref() != rows.as_slice();
        if self.scroll_key.as_ref() != Some(&key) {
            self.scroll.reset_with_uniform_height(
                rows.len(),
                compact::scaled(compact::ROW + compact::GAP, cx),
            );
            self.scroll_key = Some(key);
        } else if self.rows.len() != rows.len()
            || self.rows.iter().zip(&rows).any(|(a, b)| !a.same_layout(b))
        {
            // Keep the scroll anchor and measured heights outside the changed
            // group, rather than jumping to the top when a group is folded.
            let prefix = self
                .rows
                .iter()
                .zip(&rows)
                .take_while(|(a, b)| a.same_layout(b))
                .count();
            let suffix = self.rows[prefix..]
                .iter()
                .rev()
                .zip(rows[prefix..].iter().rev())
                .take_while(|(a, b)| a.same_layout(b))
                .count();
            self.scroll.splice(
                prefix..self.rows.len() - suffix,
                rows.len() - prefix - suffix,
            );
            // Newly expanded rows need size estimates too; zero-height unknown
            // rows otherwise make the scrollbar stop at the first few items.
            self.scroll = self
                .scroll
                .clone()
                .with_uniform_item_height(compact::scaled(compact::ROW + compact::GAP, cx));
        }
        if locate_field
            && let Some(index) = rows
                .iter()
                .position(|r| matches!(r,Row::Field(key) if Some(*key)==focused_field))
        {
            self.scroll.scroll_to_reveal_item(index);
        }
        if changed {
            self.rows = rows.into();
        }
    }
}

fn parse_array_field(field: &str) -> Option<(String, usize, String)> {
    let close = field.rfind(']')?;
    let open = field[..close].rfind('[')?;
    let index = field[open + 1..close].parse::<usize>().ok()?;
    let array_key = field[..open].to_owned();
    let suffix = field[close + 1..].trim_start_matches('.').to_owned();
    Some((array_key, index, suffix))
}

fn build_readonly_rows(fields: Vec<(String, String)>, diagnostic: Option<String>) -> Vec<Row> {
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for (field, _) in &fields {
        if let Some((array_key, index, _)) = parse_array_field(field) {
            let entry = counts.entry(array_key).or_insert(0);
            *entry = (*entry).max(index + 1);
        }
    }
    let mut rows = Vec::with_capacity(fields.len() + counts.len() + 1);
    let mut current_array: Option<(String, Option<usize>)> = None;
    for (field, value) in fields {
        if let Some((array_key, index, sub_label)) = parse_array_field(&field) {
            let is_new_array = current_array
                .as_ref()
                .is_none_or(|(key, _)| key != &array_key);
            if is_new_array {
                let label = array_key
                    .rsplit_once('.')
                    .map_or(array_key.as_str(), |(_, l)| l)
                    .to_owned();
                let count = counts.get(&array_key).copied().unwrap_or(1);
                rows.push(Row::Array {
                    key: array_key.clone(),
                    label,
                    count,
                    collapsed: false,
                });
                current_array = Some((array_key.clone(), None));
            }
            let prev_index = current_array.as_ref().and_then(|(_, idx)| *idx);
            let item_index = (prev_index != Some(index)).then_some(index);
            current_array = Some((array_key.clone(), Some(index)));
            rows.push(Row::Value {
                field,
                array_key: Some(array_key),
                label: sub_label,
                item_index,
                value,
            });
        } else {
            current_array = None;
            let label = field
                .rsplit_once('.')
                .map_or(field.as_str(), |(_, l)| l)
                .to_owned();
            rows.push(Row::Value {
                field,
                array_key: None,
                label,
                item_index: None,
                value,
            });
        }
    }
    if let Some(diagnostic) = diagnostic {
        rows.push(Row::Value {
            field: "diagnostic".into(),
            array_key: None,
            label: "diagnostic".into(),
            item_index: None,
            value: diagnostic,
        });
    }
    rows
}
