//! Resolve shared sample domains and ordered constraint calls. These typed
//! connections only accept leaves, so a delta cannot feed back into its inputs.
use super::*;
use crate::model_validation::blendshapes::{delta_sample_ids, validate_delta_rows};
use crate::{BlendShapeTargetKind as Kind, DeltaKeyforms};

#[derive(Clone)]
pub struct BoundWeights<'a> {
    pub mix: crate::BlendConstraintMix,
    pub table: Option<&'a SampleWeights>,
    pub constraints: Vec<&'a WeightConstraint>,
}

impl BoundWeights<'_> {
    pub fn active(&self) -> bool {
        self.table.is_some_and(|t| t.input_id.is_some())
            && self.constraints.iter().all(|c| c.input_id.is_some())
    }
}

pub(super) fn validate_domain<'a>(
    id: &str,
    input: &Option<String>,
    output: &str,
    samples: impl Iterator<Item = (&'a str, f32)>,
) -> Result<(), Status> {
    if input.as_deref() == Some("") || output.is_empty() {
        return Err(Status::error("INVALID_FUNCTION_PORT", id));
    }
    let mut previous = None;
    let mut ids = HashSet::new();
    for (sample, value) in samples {
        if !crate::document::valid_uuid(sample) || !ids.insert(sample) {
            return Err(Status::error("INVALID_SAMPLE_ID", sample));
        }
        if !value.is_finite() || previous.is_some_and(|v| v >= value) {
            return Err(Status::error("INVALID_KEYS", id));
        }
        previous = Some(value);
    }
    if input.is_some() && previous.is_none() {
        return Err(Status::error("INVALID_KEYS", id));
    }
    Ok(())
}

pub(super) fn validate_delta(id: &str, grid: &DeltaGrid) -> Result<(), Status> {
    if grid.output_id.is_empty() {
        return Err(Status::error("INVALID_FUNCTION_PORT", id));
    }
    unique(delta_sample_ids(&grid.rows).into_iter())?;
    validate_delta_rows(id, &grid.rows, None).into_result()
}

pub(super) fn argument(
    call: &Call,
    formal: &Option<String>,
    values: impl Iterator<Item = f32>,
    inputs: &HashMap<&str, &Input>,
) -> Result<usize, Status> {
    let Some(formal) = formal else { return Ok(0) };
    let input = call
        .arguments
        .get(formal)
        .and_then(Argument::input)
        .and_then(|actual| inputs.get(actual))
        .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", formal))?;
    let Domain::Control(domain) = input.domain else {
        return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &input.id));
    };
    for value in values {
        if value < domain.minimum || value > domain.maximum {
            return Err(Status::error("INVALID_KEYS", &input.id));
        }
    }
    Ok(1)
}

pub(super) fn link<'a>(
    graph: &'a FunctionGraph,
    calls: &HashMap<&str, &'a Call>,
    inputs: &HashMap<&str, &'a Input>,
    delta: &'a Call,
    grid: &'a DeltaGrid,
) -> Result<Route<'a>, Status> {
    let links = delta
        .weights
        .as_ref()
        .ok_or_else(|| Status::error("MISSING_WEIGHT_INPUTS", &delta.id))?;
    let mut ports = Vec::new();
    let mut source = |id: &str, table: bool| -> Result<&'a FunctionDef, Status> {
        let call = *calls
            .get(id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", id))?;
        let def = &graph.functions[&call.function_id];
        let formal = match (def, table) {
            (FunctionDef::SampleWeights(t), true) => &t.input_id,
            (FunctionDef::WeightConstraint(t), false) => &t.input_id,
            _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", id)),
        };
        if let Some(formal) = formal {
            let input = call
                .arguments
                .get(formal)
                .and_then(Argument::input)
                .and_then(|actual| inputs.get(actual))
                .copied()
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", formal))?;
            ports.push(input);
        }
        Ok(def)
    };
    let table = if let Some(id) = &links.table {
        let FunctionDef::SampleWeights(t) = source(id, true)? else {
            unreachable!()
        };
        Some(t)
    } else {
        None
    };
    let ids = delta_sample_ids(&grid.rows);
    if !ids.into_iter().eq(table
        .into_iter()
        .flat_map(|t| t.samples.iter().map(|s| s.id.as_str())))
    {
        return Err(Status::error("INVALID_SAMPLE_REFERENCE", &delta.id));
    }
    let mut constraints = Vec::with_capacity(links.constraints.len());
    for id in &links.constraints {
        let FunctionDef::WeightConstraint(c) = source(id, false)? else {
            unreachable!()
        };
        constraints.push(c);
    }
    Ok(Route {
        computed: false,
        source_id: &delta.function_id,
        port: &grid.output_id,
        inputs: ports,
        weights: Some(BoundWeights {
            table,
            constraints,
            mix: links.mix,
        }),
    })
}

pub(super) fn validate_target(
    targets: SceneTargets<'_>,
    kind: Kind,
    id: &str,
    grid: &DeltaGrid,
) -> Result<(), Status> {
    let missing = || Status::error("INVALID_BINDING_TARGET", id);
    let count = match (kind, &grid.rows) {
        (Kind::Mesh, DeltaKeyforms::Mesh(_)) => Some(
            targets
                .meshes
                .iter()
                .find(|m| m.id == id)
                .ok_or_else(missing)?
                .vertex_ids
                .len(),
        ),
        (Kind::Warp, DeltaKeyforms::Warp(_)) => Some(
            targets
                .transforms
                .iter()
                .find(|t| t.id == id)
                .and_then(|t| t.warp())
                .ok_or_else(missing)?
                .points
                .len(),
        ),
        (Kind::Rotation, DeltaKeyforms::Rotation(_))
            if targets
                .transforms
                .iter()
                .any(|t| t.id == id && t.rotation().is_some()) =>
        {
            None
        }
        (Kind::Part, DeltaKeyforms::Part(_)) if targets.parts.iter().any(|p| p.id == id) => None,
        (Kind::Offscreen, DeltaKeyforms::Offscreen(_))
            if targets.offscreens.iter().any(|o| o.id == id) =>
        {
            None
        }
        (Kind::Glue, DeltaKeyforms::Glue(_)) if targets.glues.iter().any(|g| g.id == id) => None,
        _ => return Err(missing()),
    };
    validate_delta_rows(id, &grid.rows, count).into_result()
}
