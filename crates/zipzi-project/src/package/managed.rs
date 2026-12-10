//! Ownership of obsolete output files comes from the previous publication,
//! never from filename extensions or the next export's contents alone.
use super::{validate_package_paths, ExportFile};
use crate::filesystem as io;
use std::{collections::BTreeMap, fs, path::Path};
use zipzi_core::Status;

pub(super) fn check(
    destination: &Path,
    current: &BTreeMap<String, ExportFile>,
) -> Result<(), Status> {
    let report_path = destination.join("export-report.json");
    io::reject_symlink(&report_path)?;
    #[derive(serde::Deserialize)]
    struct Report {
        managed_files: BTreeMap<String, String>,
    }
    let previous = match fs::symlink_metadata(&report_path) {
        Ok(info) if info.is_file() => {
            let bytes = fs::read(&report_path).map_err(io::io_error)?;
            serde_json::from_slice::<Report>(&bytes)
                .map_err(|e| Status::error("UNMANAGED_OUTPUT", e.to_string()))?
                .managed_files
        }
        Ok(_) => return Err(Status::error("UNMANAGED_OUTPUT", "export-report.json")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(io::io_error(error)),
    };
    // Treat the old manifest as untrusted paths; never traverse outside the output.
    validate_package_paths(previous.keys().map(String::as_str))?;
    let allowed: Vec<_> = current
        .keys()
        .chain(previous.keys())
        .map(String::as_str)
        .collect();
    fn visit(
        root: &Path,
        directory: &Path,
        current: &BTreeMap<String, ExportFile>,
        previous: &BTreeMap<String, String>,
        allowed: &[&str],
    ) -> Result<(), Status> {
        for entry in fs::read_dir(directory).map_err(io::io_error)? {
            let entry = entry.map_err(io::io_error)?;
            let kind = entry.file_type().map_err(io::io_error)?;
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|part| part.as_os_str().to_str())
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| Status::error("UNMANAGED_OUTPUT", path.display().to_string()))?
                .join("/");
            if kind.is_dir() {
                if relative != "textures"
                    && !allowed
                        .iter()
                        .any(|name| name.starts_with(&format!("{relative}/")))
                {
                    return Err(Status::error("UNMANAGED_OUTPUT", relative));
                }
                visit(root, &path, current, previous, allowed)?;
            } else if !kind.is_file() {
                return Err(Status::error("UNMANAGED_OUTPUT", relative));
            } else if relative != "export-report.json" {
                if let Some(hash) = previous.get(&relative) {
                    // A removed asset edited independently is no longer safe to delete.
                    if !current.contains_key(&relative)
                        && crate::content_sha256(&fs::read(&path).map_err(io::io_error)?) != *hash
                    {
                        return Err(Status::error("UNMANAGED_OUTPUT", relative));
                    }
                } else if current.contains_key(&relative)
                    || !io::is_os_metadata_file(&entry).map_err(io::io_error)?
                {
                    return Err(Status::error("UNMANAGED_OUTPUT", relative));
                }
            }
        }
        Ok(())
    }
    visit(destination, destination, current, &previous, &allowed)
}
