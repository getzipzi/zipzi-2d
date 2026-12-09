//! Stream and verify a managed PNG directory with a constant-size file digest.
use crate::{error, Cancellation, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use zipzi_contract::render_export::RenderReceipt;
use zipzi_project::{FileSystem, NativeFileSystem, Publication, StagedExport};

const MANIFEST: &str = "manifest.json";
const FORMAT: &str = "zipzi-png-sequence-v1";
const MANIFEST_LIMIT: usize = 4 << 20;

fn digest() -> Sha256 {
    Sha256::new_with_prefix(FORMAT)
}

fn hex_digest(hash: Sha256) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut hex, "{byte:02x}").expect("writing to String");
    }
    hex
}

fn frame_name(index: u32) -> String {
    format!("frame-{index:06}.png")
}

fn io_error(e: std::io::Error) -> zipzi_sdk::Status {
    error(
        if e.kind() == std::io::ErrorKind::StorageFull {
            "DISK_FULL"
        } else {
            "RENDER_IO"
        },
        &e.to_string(),
    )
}

pub(super) struct Sequence {
    stage: StagedExport,
    directory: PathBuf,
    digest: Sha256,
}

impl Sequence {
    pub fn new(path: &Path) -> Result<Self> {
        let stage = StagedExport::new(path)?;
        let directory = stage.payload();
        fs::create_dir(&directory).map_err(io_error)?;
        Ok(Self {
            stage,
            directory,
            digest: digest(),
        })
    }

    pub fn write(&mut self, index: u32, png: &[u8]) -> Result<()> {
        NativeFileSystem
            .write_new(&self.directory.join(frame_name(index)), png)
            .map_err(io_error)?;
        self.digest.update((png.len() as u64).to_le_bytes());
        self.digest.update(png);
        Ok(())
    }

    pub fn publish(
        self,
        receipt: &RenderReceipt,
        overwrite: bool,
        cancel: &Cancellation,
    ) -> Result<Publication> {
        let manifest = serde_json::json!({
            "format": FORMAT,
            "pixels": {"channels": "rgba8", "alpha": "straight", "color": "srgb", "origin": "top_left"},
            "plan": receipt.plan,
            "backend": receipt.backend,
            "textures": receipt.textures,
            "frames_sha256": hex_digest(self.digest),
        });
        let bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| error("RENDER_MANIFEST", &e.to_string()))?;
        if bytes.len() > MANIFEST_LIMIT {
            return Err(error(
                "RESOURCE_LIMIT",
                "Sequence manifest exceeds its output bound",
            ));
        }
        NativeFileSystem
            .write_new(&self.directory.join(MANIFEST), &bytes)
            .map_err(io_error)?;
        NativeFileSystem
            .sync_directory(&self.directory)
            .map_err(io_error)?;
        self.stage.publish(
            overwrite,
            |path, metadata| {
                if !metadata.is_dir() {
                    return Err(unmanaged("Output is not a PNG sequence directory"));
                }
                validate(path, cancel)
            },
            || cancel.check(),
        )
    }
}

fn unmanaged(message: &str) -> zipzi_sdk::Status {
    error("UNMANAGED_DESTINATION", message)
}

fn file(path: &Path) -> Result<(File, u64)> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if !metadata.is_file() {
        return Err(unmanaged("Previous sequence contains a non-file entry"));
    }
    Ok((File::open(path).map_err(io_error)?, metadata.len()))
}

fn validate(path: &Path, cancel: &Cancellation) -> Result<()> {
    let (manifest, _) = file(&path.join(MANIFEST))
        .map_err(|_| unmanaged("Output has no readable Zipzi sequence manifest"))?;
    let mut bytes = Vec::new();
    manifest
        .take(MANIFEST_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > MANIFEST_LIMIT {
        return Err(unmanaged(
            "Previous sequence manifest exceeds its size bound",
        ));
    }
    let previous: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| unmanaged("Previous sequence manifest is invalid"))?;
    let count = previous
        .pointer("/plan/time/frame_count")
        .and_then(serde_json::Value::as_u64)
        .and_then(|count| u32::try_from(count).ok())
        .filter(|count| *count > 0)
        .ok_or_else(|| unmanaged("Previous sequence has an invalid frame count"))?;
    if previous["format"] != FORMAT {
        return Err(unmanaged("Output was not created as a Zipzi PNG sequence"));
    }
    let mut entries = 0u64;
    for entry in fs::read_dir(path).map_err(io_error)? {
        cancel.check()?;
        entry.map_err(io_error)?;
        entries += 1;
        if entries > u64::from(count) + 1 {
            return Err(unmanaged("Output contains additional files"));
        }
    }
    if entries != u64::from(count) + 1 {
        return Err(unmanaged("Some previous sequence files are missing"));
    }
    let mut hash = digest();
    let mut buffer = [0; 32 << 10];
    for index in 0..count {
        cancel.check()?;
        let (mut frame, length) = file(&path.join(frame_name(index)))
            .map_err(|_| unmanaged("A previous sequence frame is missing or changed"))?;
        hash.update(length.to_le_bytes());
        loop {
            cancel.check()?;
            let read = frame.read(&mut buffer).map_err(io_error)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
        }
    }
    if previous["frames_sha256"] != hex_digest(hash) {
        return Err(unmanaged("Previous sequence frames have changed"));
    }
    Ok(())
}
