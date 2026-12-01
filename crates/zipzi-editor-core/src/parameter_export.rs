//! Read-only export preflight for parameter namespace edits.
use crate::{Document, EditorCommand};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterExportDiagnostic {
    pub resource: String,
    pub code: String,
    pub message: String,
    pub introduced: bool,
}

impl Document {
    pub fn parameter_export_diagnostics(
        &self,
        command: &EditorCommand,
    ) -> Vec<ParameterExportDiagnostic> {
        let invalid = |status: zipzi_core::Status| {
            vec![ParameterExportDiagnostic {
                resource: "Candidate".into(),
                code: status.code,
                message: status.message,
                introduced: true,
            }]
        };
        let mut candidate = self.model().builder();
        let intent = match command {
            EditorCommand::CreateParameter(draft)
            | EditorCommand::CreateParameterChecked { draft, .. } => Some(
                zipzi_contract::document::OrganizationEdit::CreateParameter {
                    parameter: draft.parameter(&uuid::Uuid::new_v4().to_string()),
                    group_id: draft.group_id.clone(),
                    before: None,
                },
            ),
            EditorCommand::DeleteParameter { id, .. } => {
                Some(zipzi_contract::document::OrganizationEdit::Delete {
                    ids: vec![id.clone()],
                    policy: zipzi_contract::document::OrganizationDeletePolicy::Contents,
                })
            }
            EditorCommand::CreateParameterGroup { draft, .. }
            | EditorCommand::UpdateParameterGroup { draft, .. } => {
                let id = match command {
                    EditorCommand::UpdateParameterGroup { id, .. } => Some(id.as_str()),
                    _ => None,
                };
                match self.group_intent(id, draft) {
                    Ok(intent) => Some(intent),
                    Err(err) => {
                        return invalid(zipzi_core::Status::error(
                            "INVALID_PARAMETER_GROUP",
                            err.to_string(),
                        ));
                    }
                }
            }
            EditorCommand::DeleteParameterGroup { id, .. } => {
                Some(zipzi_contract::document::OrganizationEdit::Delete {
                    ids: vec![id.clone()],
                    policy: zipzi_contract::document::OrganizationDeletePolicy::Dissolve,
                })
            }
            EditorCommand::UpdateParameter { id, draft, .. } => {
                let status = candidate.replace_parameter(draft.parameter(id));
                if let Err(status) = status {
                    return invalid(status);
                }
                (candidate
                    .preview()
                    .ok()
                    .as_ref()
                    .and_then(|state| state.parameter_group_for(id).map(str::to_owned))
                    .as_deref()
                    != draft.group_id.as_deref())
                .then(|| zipzi_contract::document::OrganizationEdit::Move {
                    ids: vec![id.clone()],
                    destination: zipzi_contract::document::OrganizationCollection::Parameters {
                        group_id: draft.group_id.clone(),
                    },
                    before: None,
                })
            }
            _ => None,
        };
        if let Some(intent) = intent {
            if let Err(status) = candidate.edit_organization(intent) {
                return invalid(status);
            }
        } else if !matches!(command, EditorCommand::UpdateParameter { .. }) {
            return Vec::new();
        }
        let candidate = match candidate.freeze() {
            Ok(candidate) => candidate,
            Err(status) => return invalid(status),
        };
        zipzi_sdk::parameter_export_diagnostics(&self.model(), &candidate.state)
            .into_iter()
            .map(|issue| {
                let name = issue
                    .resource_id
                    .as_ref()
                    .and_then(|id| match issue.format.as_str() {
                        "Motion" => candidate.state.motion(id).map(|m| &m.name),
                        "Expression" => candidate.state.expression(id).map(|e| &e.name),
                        _ => None,
                    });
                ParameterExportDiagnostic {
                    resource: name.map_or_else(
                        || issue.format.to_string(),
                        |name| format!("{}: {name}", issue.format),
                    ),
                    code: issue.code,
                    message: issue.message,
                    introduced: issue.introduced,
                }
            })
            .collect()
    }
}
