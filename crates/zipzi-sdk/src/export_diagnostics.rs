use std::collections::HashSet;
use zipzi_core::state::DocumentState;
use zipzi_project::parameter_export_issues;

pub use zipzi_contract::authoring::reports::ParameterExportDiagnostic;
pub fn parameter_export_diagnostics(
    before: &DocumentState,
    candidate: &DocumentState,
) -> Vec<ParameterExportDiagnostic> {
    let prior: HashSet<_> = parameter_export_issues(before)
        .into_iter()
        .map(|e| (e.format, e.resource_id, e.code))
        .collect();
    parameter_export_issues(candidate)
        .into_iter()
        .map(|issue| {
            let introduced =
                !prior.contains(&(issue.format, issue.resource_id.clone(), issue.code.clone()));
            ParameterExportDiagnostic {
                format: issue.format.into(),
                resource_id: issue.resource_id,
                code: issue.code,
                message: issue.message,
                introduced,
            }
        })
        .collect()
}
