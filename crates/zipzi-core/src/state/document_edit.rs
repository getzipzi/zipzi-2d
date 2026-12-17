use super::*;
#[derive(Debug, Clone)]
pub struct DocumentOutcome {
    pub affected: Vec<String>,
    pub losses: Vec<String>,
}
document_reads! {
    pub fn document_value(&self, field: DocumentField) -> Result<DocumentValue, Status> {
        Ok(match field {
            DocumentField::Layout => DocumentValue::Layout(self.model3_settings().layout.clone()),
            DocumentField::ExportSettings => DocumentValue::ExportSettings(self.setup().export),
            DocumentField::SourceCanvas => DocumentValue::SourceCanvas(self.setup().source_canvas),
            _ => {
                return Err(Status::error(
                    "SOURCE_METADATA_READ_ONLY",
                    "Inspect source metadata through its typed read API",
                ));
            }
        })
    }
}
impl DocumentBuilder {
    pub fn edit_document(
        &mut self,
        intent: DocumentAuthoringEdit,
    ) -> Result<DocumentOutcome, Status> {
        self.write(|this| this.apply_document_edit(intent))
    }

    fn apply_document_edit(
        &mut self,
        intent: DocumentAuthoringEdit,
    ) -> Result<DocumentOutcome, Status> {
        let mut outcome = DocumentOutcome {
            affected: vec![self.content.id.clone()],
            losses: Vec::new(),
        };
        match intent {
            DocumentAuthoringEdit::Patch { expected, value } => {
                if expected.field() != value.field() {
                    return Err(Status::error("WRONG_DOCUMENT_FIELD", "Field type changed"));
                }
                if self.document_value(expected.field())? != expected {
                    return Err(Status::error("STALE_FIELD", "Document property changed"));
                }
                match value {
                    DocumentValue::Layout(layout) => {
                        let mut settings = self.model3_settings().clone();
                        settings.layout = layout;
                        self.replace_model3_settings(settings)?;
                    }
                    DocumentValue::ExportSettings(export) => {
                        self.set_setup(ModelSetup {
                            export,
                            ..self.setup()
                        })?;
                    }
                    DocumentValue::SourceCanvas(_) => {
                        return Err(Status::error(
                            "SOURCE_METADATA_READ_ONLY",
                            "Source canvas is import provenance",
                        ));
                    }
                }
            }
            DocumentAuthoringEdit::RepairMissingAttachment {
                path,
                attachment_id,
            } => {
                if let Some(id) = &attachment_id {
                    if !self.package_attachments().iter().any(|a| a.id == *id) {
                        return Err(Status::error("MISSING_ATTACHMENT", id));
                    }
                }
                let matches = |reference: &Option<AttachmentRef>| matches!(reference, Some(AttachmentRef::Unresolved { path: old }) if old == &path);
                let mut groups = self.motion_groups().clone();
                let mut roots = self.motion_roots().clone();
                let mut settings = self.model3_settings().clone();
                let replacement = attachment_id.as_ref().map(|id| AttachmentRef::Resolved {
                    attachment_id: id.clone(),
                });
                let mut found = false;
                for e in groups
                    .iter_mut()
                    .flat_map(|g| &mut g.entries)
                    .chain(&mut roots)
                {
                    if matches(&e.sound) {
                        self.authoring_unlocked(&e.id)?;
                        e.sound = replacement.clone();
                        outcome.affected.push(e.id.clone());
                        found = true;
                    }
                }
                for r in [&mut settings.user_data, &mut settings.motion_sync] {
                    if matches(r) {
                        *r = replacement.clone();
                        found = true;
                    }
                }
                if !found
                    && (attachment_id.is_some() || !self.missing_attachments().contains(&path))
                {
                    return Err(Status::error("MISSING_REFERENCE", path));
                }
                self.replace_model3_settings(settings)?;
                self.set_motion_groups(groups)?;
                self.set_motion_roots(roots)?;
                let mut missing = self.missing_attachments().clone();
                missing.retain(|s| s != &path);
                self.set_missing_attachments(missing)?;
            }
            DocumentAuthoringEdit::RepairCdiParameter {
                runtime_id,
                parameter_id,
            } => {
                let target = if let Some(id) = &parameter_id {
                    self.authoring_unlocked(id)?;
                    Some(
                        self.parameter(id)
                            .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?,
                    )
                } else {
                    None
                };
                let mut found = false;
                let mut display = self.display_info().clone();
                let mut entries = Vec::new();
                for entry in display.parameters.take().unwrap_or_default() {
                    match entry {
                        CdiParameterEntry::Unresolved {
                            runtime_id: old,
                            name,
                            group_id,
                            extensions,
                        } if old == runtime_id => {
                            if let Some(group) = &group_id {
                                self.authoring_unlocked(group)?;
                            }
                            found = true;
                            if let Some(parameter) = target {
                                outcome.record_repair(
                                    &runtime_id,
                                    &name,
                                    &parameter.id,
                                    &parameter.name,
                                    "Parameter",
                                );
                                entries.push(CdiParameterEntry::Resolved {
                                    parameter_id: parameter.id.clone(),
                                    group_id,
                                    extensions,
                                });
                            }
                        }
                        other => entries.push(other),
                    }
                }
                if !found {
                    return Err(Status::error("MISSING_REFERENCE", runtime_id));
                }
                display.parameters = Some(entries);
                self.replace_display_info(display)?;
            }
            DocumentAuthoringEdit::RepairCdiPart {
                runtime_id,
                part_id,
            } => {
                let target = if let Some(id) = &part_id {
                    self.authoring_unlocked(id)?;
                    Some(
                        self.part(id)
                            .ok_or_else(|| Status::error("MISSING_PART", id))?,
                    )
                } else {
                    None
                };
                let mut found = false;
                let mut display = self.display_info().clone();
                let mut entries = Vec::new();
                for entry in display.parts.take().unwrap_or_default() {
                    match entry {
                        CdiPartEntry::Unresolved {
                            runtime_id: old,
                            name,
                            extensions,
                        } if old == runtime_id => {
                            found = true;
                            if let Some(part) = target {
                                outcome.record_repair(
                                    &runtime_id,
                                    &name,
                                    &part.id,
                                    &part.name,
                                    "Part",
                                );
                                entries.push(CdiPartEntry::Resolved {
                                    part_id: part.id.clone(),
                                    extensions,
                                });
                            }
                        }
                        other => entries.push(other),
                    }
                }
                if !found {
                    return Err(Status::error("MISSING_REFERENCE", runtime_id));
                }
                display.parts = Some(entries);
                self.replace_display_info(display)?;
            }
        }
        Ok(outcome)
    }
}

impl DocumentOutcome {
    fn record_repair(
        &mut self,
        runtime_id: &str,
        imported: &str,
        id: &str,
        name: &str,
        kind: &str,
    ) {
        self.affected.push(id.to_owned());
        if name != imported {
            self.losses.push(format!(
                "{runtime_id}: imported display name {imported:?} is replaced by the target {kind} name"
            ));
        }
    }
}
