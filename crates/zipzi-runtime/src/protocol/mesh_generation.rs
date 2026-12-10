//! Bounded detached mesh generation for the v4 protocol.
use serde::Deserialize;
use serde_json::Value;
use zipzi_contract::authoring::MeshGeometry;
use zipzi_sdk::{
    adaptive_mesh::{
        fill_existing_geometry_with_control, generate_mesh_with_control, MeshError,
        MeshGenerationStage, MeshSettings,
    },
    Status,
};

const MAX_PIXELS: usize = 4_194_304;
const MAX_VERTICES: usize = 65_534;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Edges,
    Interior,
    Full,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    width: u32,
    height: u32,
    stage: Stage,
    #[serde(default)]
    alpha_hex: String,
    geometry: Option<MeshGeometry>,
    #[serde(default)]
    settings: MeshSettings,
}

fn invalid(message: impl Into<String>) -> Status {
    Status::error("INVALID_ARGUMENT", message)
}
fn mesh_failure(err: MeshError) -> Status {
    Status::error(
        match err {
            MeshError::Input | MeshError::Options => "INVALID_ARGUMENT",
            MeshError::Empty => "MESH_EMPTY_FOREGROUND",
            MeshError::Limit => "MESH_GENERATION_LIMIT",
            MeshError::Cancelled => "CANCELLED",
            MeshError::Geometry(_) => "MESH_GENERATION_FAILED",
        },
        err.to_string(),
    )
}

pub(super) fn generate(input: Value) -> Result<MeshGeometry, Status> {
    admit(input)?.run(|| true)
}

pub(crate) fn admit(mut input: Value) -> Result<Input, Status> {
    if let Some((request, preset)) = input
        .as_object_mut()
        .and_then(|request| request.remove("preset").map(|name| (request, name)))
    {
        if preset.as_str() != Some("soft_alpha") {
            return Err(invalid("Unknown mesh preset; expected soft_alpha"));
        }
        let mut settings = serde_json::to_value(MeshSettings::default().soft_alpha())
            .map_err(|e| invalid(e.to_string()))?;
        if let Some(overrides) = request.get("settings") {
            let overrides = overrides
                .as_object()
                .ok_or_else(|| invalid("Expected mesh settings object"))?;
            settings.as_object_mut().unwrap().extend(overrides.clone());
        }
        request.insert("settings".into(), settings);
    }
    let input: Input = serde_json::from_value(input).map_err(|e| invalid(e.to_string()))?;
    let Input {
        width,
        height,
        ref stage,
        settings,
        ref alpha_hex,
        ref geometry,
    } = input;
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0
        || pixels > MAX_PIXELS as u64
        || width.max(height) > 16384
        || settings.max_vertices > MAX_VERTICES
    {
        return Err(invalid("Mesh request exceeds dimension or vertex limits"));
    }
    if matches!(stage, Stage::Interior) {
        let g = geometry
            .as_ref()
            .ok_or_else(|| invalid("Interior requires geometry"))?;
        let n = g.vertex_ids.len();
        if !alpha_hex.is_empty()
            || n > MAX_VERTICES
            || g.triangles.len() > MAX_VERTICES * 2
            || g.positions.len() != n
            || g.uvs.len() != n
            || g.positions
                .iter()
                .chain(&g.uvs)
                .any(|p| !p.x.is_finite() || !p.y.is_finite())
        {
            return Err(invalid(
                "Invalid interior geometry or unexpected alpha bytes",
            ));
        }
    } else if geometry.is_some() || alpha_hex.len() != pixels as usize * 2 {
        return Err(invalid(
            "Edges and full require exactly one alpha byte per pixel",
        ));
    }
    Ok(input)
}

impl Input {
    pub(crate) fn workspace_bytes(&self) -> Result<usize, Status> {
        let samples = self.width as usize * self.height as usize;
        let wrap = match self.stage {
            Stage::Interior => 0,
            Stage::Full | Stage::Edges => self
                .settings
                .wrap_workspace_bytes(self.width, self.height)
                .map_err(mesh_failure)?,
        };
        // The hex input and decoded alpha coexist with the padded contour workspace.
        let geometry = samples * 48 + self.settings.max_vertices * 384;
        Ok((1 << 20) + geometry.max(samples * 3 + wrap))
    }

    pub(crate) fn run(self, keep_running: impl Fn() -> bool) -> Result<MeshGeometry, Status> {
        let Input {
            width,
            height,
            stage,
            settings,
            alpha_hex,
            geometry,
        } = self;
        if matches!(stage, Stage::Interior) {
            return fill_existing_geometry_with_control(
                &geometry.expect("admitted interior geometry"),
                width,
                height,
                &settings,
                keep_running,
            )
            .map_err(mesh_failure);
        }
        let nibble = |c: u8| {
            (c as char)
                .to_digit(16)
                .ok_or_else(|| invalid("Invalid alpha hex"))
        };
        let alpha = alpha_hex
            .as_bytes()
            .chunks_exact(2)
            .map(|b| Ok(((nibble(b[0])? << 4) | nibble(b[1])?) as u8))
            .collect::<Result<Vec<_>, Status>>()?;
        let stage = if matches!(stage, Stage::Full) {
            MeshGenerationStage::Full
        } else {
            MeshGenerationStage::Edges
        };
        generate_mesh_with_control(width, height, &alpha, &settings, stage, keep_running)
            .map(|output| output.geometry)
            .map_err(mesh_failure)
    }
}

#[cfg(test)]
#[path = "mesh_generation_tests.rs"]
mod tests;
