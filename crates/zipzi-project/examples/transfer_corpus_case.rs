//! One production import and publication, isolated by the corpus runner.
use std::{env, path::Path, process::ExitCode};

use serde_json::json;
use zipzi_core::Status;
use zipzi_project::{ImportedProject, ProjectImporter, TransferFormat, TransferSnapshot};

fn import(format: TransferFormat, source: &Path) -> Result<ImportedProject, Status> {
    let importer = ProjectImporter::default();
    if format == TransferFormat::Spine {
        return importer.import_spine(source);
    }
    let (result, project, report) = importer.import_model3(source);
    println!(
        "{}",
        json!({
            "stage": "import_diagnostics",
            "warnings": result.warnings,
            "resources": result.diagnostics.iter().map(|issue| json!({
                "asset": issue.asset_id, "code": issue.code, "message": issue.message,
            })).collect::<Vec<_>>(),
            "unimported_attachments": report.map(|report| report.unimported_attachments),
        })
    );
    if !result.status.is_ok() {
        return Err(result.status);
    }
    if !result.resources_complete() {
        return Err(Status::error(
            "INCOMPLETE_RESOURCES",
            "Model import has resource diagnostics",
        ));
    }
    project.ok_or_else(|| Status::error("NO_IMPORTED_PROJECT", "Model import returned no project"))
}

fn run(
    format: TransferFormat,
    source: &Path,
    destination: &Path,
) -> Result<(), (&'static str, Status)> {
    let project = import(format, source).map_err(|status| ("import", status))?;
    println!(
        "{}",
        json!({
            "stage": "import", "ok": true,
            "meshes": project.document.mesh_order().len(),
            "motions": project.document.motion_order().len(),
            "parameters": project.document.parameter_order().len(),
        })
    );
    let snapshot =
        TransferSnapshot::new(project.document, project.resources, project.protected_paths)
            .map_err(|status| ("snapshot", status))?;
    let publication = snapshot
        .publish(format, destination)
        .map_err(|status| ("publish", status))?;
    let entry = match format {
        TransferFormat::Runtime => destination.join("model.model3.json"),
        TransferFormat::Spine => destination.join("skeleton.json"),
        TransferFormat::Psd => unreachable!(),
    };
    if !entry.is_file() {
        return Err((
            "publish",
            Status::error("MISSING_EXPORT_ENTRY", entry.display().to_string()),
        ));
    }
    println!(
        "{}",
        json!({
            "stage": "publish", "ok": true, "entry": entry,
            "warnings": publication.warnings, "notices": publication.notices,
        })
    );
    Ok(())
}

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let format = match args.first().and_then(|arg| arg.to_str()) {
        Some("cubism-runtime") => Some(TransferFormat::Runtime),
        Some("spine") => Some(TransferFormat::Spine),
        _ => None,
    };
    let Some(format) = format.filter(|_| args.len() == 3) else {
        eprintln!("usage: transfer_corpus_case <cubism-runtime|spine> SOURCE DESTINATION");
        return ExitCode::FAILURE;
    };
    match run(format, Path::new(&args[1]), Path::new(&args[2])) {
        Ok(()) => ExitCode::SUCCESS,
        Err((stage, status)) => {
            println!(
                "{}",
                json!({"stage": stage, "ok": false, "code": status.code, "message": status.message})
            );
            ExitCode::FAILURE
        }
    }
}
