//! Expression wire to persistent document UUIDs, and strict export.
use crate::export_preflight::OpaqueExportProblemCode;
use std::collections::{BTreeMap, HashMap};

use thiserror::Error;
use zipzi_core::document::{ExpressionAsset, ExpressionBlend, ExpressionEntry, ExpressionTarget};
use zipzi_core::state::DocumentState;
use zipzi_live2d::exp3::{
    decode_exp3, encode_exp3, Expression3, Expression3Parameter, ExpressionError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionDiagnostic {
    pub code: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug)]
pub struct ExpressionImport {
    pub candidate: DocumentState,
    pub diagnostics: Vec<ExpressionDiagnostic>,
}

#[derive(Debug, Error)]
#[error("Expression {code} at {path}: {message}")]
pub struct ExpressionProjectError {
    pub code: String,
    pub path: String,
    pub message: String,
}

fn error(
    code: impl Into<String>,
    path: impl Into<String>,
    message: impl Into<String>,
) -> ExpressionProjectError {
    ExpressionProjectError {
        code: code.into(),
        path: path.into(),
        message: message.into(),
    }
}

fn wire_error(value: ExpressionError) -> ExpressionProjectError {
    error(value.code, value.path, value.message)
}

fn parameter_ids(
    document: &DocumentState,
    asset: Option<&ExpressionAsset>,
) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    for id in document.parameter_order() {
        ids.insert(
            id.clone(),
            document
                .parameter(id)
                .expect("ordered parameter exists")
                .runtime_id
                .clone(),
        );
    }
    if let Some(asset) = asset {
        for entry in &asset.entries {
            if let ExpressionTarget::Unresolved { runtime_id } = &entry.target {
                ids.insert(format!("unresolved:{runtime_id}"), runtime_id.clone());
            }
        }
    }
    ids
}

fn content_hash(asset: &ExpressionAsset) -> String {
    let extensions = asset
        .authoring_extensions()
        .expect("validated expression extensions serialize");
    let payload = serde_json::to_vec(&(
        &asset.name,
        &asset.file_type,
        asset.fade_in,
        asset.fade_out,
        &asset.entries,
        extensions,
    ))
    .expect("validated expression content serializes");
    crate::content_sha256(&payload)
}

/// Build an isolated candidate. Absent parameter targets remain repairable in
/// the project and are returned as diagnostics; strict export rejects them.
pub fn import_expression3(
    document: &DocumentState,
    id: &str,
    name: &str,
    text: &str,
) -> Result<ExpressionImport, ExpressionProjectError> {
    let (asset, diagnostics) = decode_expression_asset(document, id, name, text)?;
    let mut candidate = document.builder();
    let result = if candidate.expression(id).is_some() {
        candidate.replace_expression(asset)
    } else {
        candidate.create_expression(asset)
    };
    result.map_err(|status| error(status.code, "$", status.message))?;
    Ok(ExpressionImport {
        candidate: candidate
            .freeze()
            .map_err(|s| error(s.code, "$", s.message))?
            .state,
        diagnostics,
    })
}

pub(crate) fn decode_expression_asset(
    document: &DocumentState,
    id: &str,
    name: &str,
    text: &str,
) -> Result<(ExpressionAsset, Vec<ExpressionDiagnostic>), ExpressionProjectError> {
    let wire = decode_exp3(text).map_err(wire_error)?;
    let parameters: HashMap<_, _> = document
        .parameter_order()
        .iter()
        .map(|id| {
            let parameter = document.parameter(id).expect("ordered parameter exists");
            (parameter.runtime_id.as_str(), id.as_str())
        })
        .collect();
    let mut diagnostics = Vec::new();
    let entries = wire
        .parameters
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let target = if let Some(parameter_id) = parameters.get(entry.id.as_str()) {
                ExpressionTarget::Resolved {
                    parameter_id: (*parameter_id).into(),
                }
            } else {
                diagnostics.push(ExpressionDiagnostic {
                    code: "UNRESOLVED_PARAMETER".into(),
                    path: format!("$.Parameters[{index}].Id"),
                    message: format!("{} is absent from the model", entry.id),
                });
                ExpressionTarget::Unresolved {
                    runtime_id: entry.id,
                }
            };
            ExpressionEntry {
                id: uuid::Uuid::new_v4().to_string(),
                target,
                value: entry.value,
                blend: entry.blend.map(|blend| match blend {
                    zipzi_live2d::exp3::ExpressionBlend::Add => ExpressionBlend::Add,
                    zipzi_live2d::exp3::ExpressionBlend::Multiply => ExpressionBlend::Multiply,
                    zipzi_live2d::exp3::ExpressionBlend::Overwrite => ExpressionBlend::Overwrite,
                }),
                extensions: entry.extensions,
            }
        })
        .collect();
    let mut asset =
        ExpressionAsset::from_authoring_payload(zipzi_contract::document::ExpressionAsset {
            id: id.into(),
            name: name.into(),
            file_type: wire.file_type,
            fade_in: wire.fade_in,
            fade_out: wire.fade_out,
            entries,
            extensions: wire.extensions,
            opaque_source_ids: None,
            opaque_source_content_hash: None,
        })
        .map_err(|status| error(status.code, "$", status.message))?;
    if asset.has_extensions() {
        asset.opaque_source_ids = Some(parameter_ids(document, Some(&asset)));
        asset.opaque_source_content_hash = Some(content_hash(&asset));
    }
    Ok((asset, diagnostics))
}

/// Emit a Framework-compatible exp3 file using current model runtime IDs.
pub fn export_expression3(
    document: &DocumentState,
    id: &str,
) -> Result<String, ExpressionProjectError> {
    export_expression_entries(document, id, ExpressionExport::Strict)
}

/// Explicitly export the same executable subset used by preview. Callers should
/// present the projection's disabled entries before accepting this loss.
pub fn export_available_expression3(
    document: &DocumentState,
    id: &str,
) -> Result<String, ExpressionProjectError> {
    export_expression_entries(document, id, ExpressionExport::Available)
}
pub(crate) fn opaque_export_problems(
    document: &DocumentState,
    asset: &ExpressionAsset,
) -> Vec<crate::OpaqueExportProblem> {
    use crate::OpaqueExportProblem as P;
    if !(asset.has_extensions()) {
        return vec![];
    }
    let mut problems = vec![];
    if asset.opaque_source_ids.is_none() {
        problems.push(P::ProvenanceMissing);
    } else if asset.opaque_source_ids.as_ref() != Some(&parameter_ids(document, Some(asset))) {
        problems.push(P::NamespaceChanged);
    }
    if asset.opaque_source_content_hash.as_deref() != Some(content_hash(asset).as_str()) {
        problems.push(P::ContentChanged);
    }
    problems
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ExpressionExport {
    Strict,
    Available,
    RuntimePackage,
}

pub(crate) fn export_expression_entries(
    document: &DocumentState,
    id: &str,
    mode: ExpressionExport,
) -> Result<String, ExpressionProjectError> {
    document
        .check_expression_export(id)
        .map_err(|s| error(s.code, format!("expression/{id}"), s.message))?;
    let asset = document
        .expression(id)
        .ok_or_else(|| error("MISSING_EXPRESSION", "$", id))?;
    if let Some(problem) = opaque_export_problems(document, asset).first() {
        return Err(error(
            problem.code(),
            "$",
            "Imported opaque fields no longer match their provenance",
        ));
    }
    let projection = document
        .expression_projection(id)
        .map_err(|s| error(s.code, "$", s.message))?;
    if mode == ExpressionExport::Available
        && !projection.disabled.is_empty()
        && asset.has_extensions()
    {
        return Err(error(
            "OPAQUE_CONTENT_CHANGED",
            "$",
            "Omitting entries could alter opaque expression data",
        ));
    }
    let mut parameters = Vec::with_capacity(asset.entries.len());
    for (index, entry) in asset.entries.iter().enumerate() {
        if mode == ExpressionExport::Available && projection.native_to_runtime[&entry.id].is_none()
        {
            continue;
        }
        let runtime_id = match &entry.target {
            ExpressionTarget::Resolved { parameter_id } => document
                .parameter(parameter_id)
                .ok_or_else(|| {
                    error(
                        "MISSING_PARAMETER",
                        format!("$.Parameters[{index}].Id"),
                        parameter_id,
                    )
                })?
                .runtime_id
                .clone(),
            ExpressionTarget::Unspecified => {
                return Err(error(
                    "UNCONFIGURED_PARAMETER",
                    format!("$.Parameters[{index}].Id"),
                    format!("Entry {} has no parameter", entry.id),
                ))
            }
            // Framework expressions can address virtual parameters by runtime ID.
            ExpressionTarget::Unresolved { runtime_id }
                if mode == ExpressionExport::RuntimePackage
                    && document.parameter_by_runtime_id(runtime_id).is_none() =>
            {
                runtime_id.clone()
            }
            ExpressionTarget::Unresolved { runtime_id } => {
                return Err(error(
                    "UNRESOLVED_PARAMETER",
                    format!("$.Parameters[{index}].Id"),
                    runtime_id,
                ))
            }
        };
        parameters.push(Expression3Parameter {
            id: runtime_id,
            value: entry.value,
            blend: entry.blend.map(|blend| match blend {
                ExpressionBlend::Add => zipzi_live2d::exp3::ExpressionBlend::Add,
                ExpressionBlend::Multiply => zipzi_live2d::exp3::ExpressionBlend::Multiply,
                ExpressionBlend::Overwrite => zipzi_live2d::exp3::ExpressionBlend::Overwrite,
            }),
            extensions: entry.extensions.clone(),
        });
    }
    encode_exp3(&Expression3 {
        file_type: asset.file_type.clone(),
        fade_in: asset.fade_in,
        fade_out: asset.fade_out,
        parameters: Some(parameters),
        extensions: asset.extensions.clone(),
    })
    .map_err(wire_error)
}
