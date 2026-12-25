//! Read-only expression projection. Query/version provenance stays with callers.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpressionDisabledReason {
    NeedsConfiguration,
    UnresolvedParameter { runtime_id: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisabledExpressionEntry {
    pub entry_id: String,
    pub reason: ExpressionDisabledReason,
}

impl DisabledExpressionEntry {
    /// Only the target determines availability. Listing expression resources
    /// does not need a compiled function or a native-to-runtime index.
    pub fn from_entry(entry: &ExpressionEntry) -> Option<Self> {
        let reason = match &entry.target {
            ExpressionTarget::Unspecified => ExpressionDisabledReason::NeedsConfiguration,
            ExpressionTarget::Unresolved { runtime_id } => {
                ExpressionDisabledReason::UnresolvedParameter {
                    runtime_id: runtime_id.clone(),
                }
            }
            ExpressionTarget::Resolved { .. } => return None,
        };
        Some(Self {
            entry_id: entry.id.clone(),
            reason,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ExpressionProjection {
    pub entries: Vec<ExpressionEntry>,
    pub(crate) linked: Option<(
        std::sync::Arc<crate::function::FunctionProgram>,
        String,
        Vec<String>,
    )>,
    pub(crate) curves: BTreeMap<String, (crate::curve::CompiledCurve, bool)>,
    pub native_to_runtime: BTreeMap<String, Option<usize>>,
    pub runtime_to_native: Vec<String>,
    pub disabled: Vec<DisabledExpressionEntry>,
}
impl Model<'_> {
    pub(crate) fn project_contributions(
        &self,
        entries: impl Iterator<Item = ExpressionEntry>,
    ) -> Result<ExpressionProjection, Status> {
        let mut result = ExpressionProjection {
            entries: vec![],
            linked: None,
            curves: BTreeMap::new(),
            native_to_runtime: BTreeMap::new(),
            runtime_to_native: vec![],
            disabled: vec![],
        };
        for entry in entries {
            if matches!(&entry.target, ExpressionTarget::Resolved { parameter_id }
                if self.get_parameter(parameter_id).is_none())
            {
                return Err(Status::error("MISSING_PARAMETER", &entry.id));
            }
            if let Some(disabled) = DisabledExpressionEntry::from_entry(&entry) {
                result.native_to_runtime.insert(entry.id.clone(), None);
                result.disabled.push(disabled);
            } else {
                result
                    .native_to_runtime
                    .insert(entry.id.clone(), Some(result.entries.len()));
                result.runtime_to_native.push(entry.id.clone());
                result.entries.push(entry);
            }
        }
        Ok(result)
    }
}

impl ExpressionProjection {
    /// One pure sample for all first matching, connected rows of this activation.
    pub fn sample_links(
        &self,
        elapsed: f32,
        values: &BTreeMap<String, f32>,
    ) -> Result<crate::function::Samples, Status> {
        use crate::function::{Arguments, Domain, FunctionDef};
        let Some((program, root, outputs)) = &self.linked else {
            return Ok(Default::default());
        };
        let Some(FunctionDef::Composite(body)) = program.definition(root) else {
            return Err(Status::error("MISSING_EXPRESSION", root));
        };
        let mut args = Arguments::new();
        for input in &body.inputs {
            let value = if let Some(id) = input.id.strip_prefix("before/") {
                *values
                    .get(id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?
            } else if let Domain::Seconds { duration, .. } = input.domain {
                elapsed.clamp(0., duration)
            } else {
                elapsed.max(0.)
            };
            args.insert(input.id.clone(), value);
        }
        program.sample_outputs(
            root,
            &args,
            &outputs.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    }

    pub fn contribution(&self, entry: &ExpressionEntry, elapsed: f32) -> f32 {
        self.curves
            .get(&entry.id)
            .map_or(entry.value, |(curve, restricted)| {
                crate::curve::sample_motion_curve(curve, elapsed.max(0.), *restricted)
            })
    }

    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + crate::state::expression_entries_bytes(&self.entries)
            + self
                .curves
                .iter()
                .map(|(id, (c, _))| {
                    let point = std::mem::size_of::<crate::curve::CompiledSegment>()
                        + std::mem::size_of::<zipzi_contract::motion_curve::MotionFrameStep>();
                    id.capacity() + 128 + c.segments.capacity() * point
                })
                .sum::<usize>()
            + self
                .runtime_to_native
                .iter()
                .map(|id| std::mem::size_of::<String>() + id.capacity())
                .sum::<usize>()
            + self
                .native_to_runtime
                .keys()
                .map(|id| 64 + id.capacity())
                .sum::<usize>()
            + self
                .disabled
                .iter()
                .map(|e| {
                    std::mem::size_of::<DisabledExpressionEntry>()
                        + e.entry_id.capacity()
                        + match &e.reason {
                            ExpressionDisabledReason::UnresolvedParameter { runtime_id } => {
                                runtime_id.capacity()
                            }
                            _ => 0,
                        }
                })
                .sum::<usize>()
    }
}
