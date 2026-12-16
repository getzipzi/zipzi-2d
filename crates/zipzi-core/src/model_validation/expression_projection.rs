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

#[derive(Debug, Clone)]
pub struct ExpressionProjection {
    pub entries: Vec<ExpressionEntry>,
    pub(crate) curves: BTreeMap<String, (crate::curve::CompiledCurve, bool)>,
    pub native_to_runtime: BTreeMap<String, Option<usize>>,
    pub runtime_to_native: Vec<String>,
    pub disabled: Vec<DisabledExpressionEntry>,
}
impl Model<'_> {
    pub(crate) fn expression_projection(&self, id: &str) -> Result<ExpressionProjection, Status> {
        let asset = self
            .get_expression(id)
            .ok_or_else(|| Status::error("MISSING_EXPRESSION", id))?;
        self.project_contributions(asset.entries.iter().cloned())
    }

    pub(crate) fn project_contributions(
        &self,
        entries: impl Iterator<Item = ExpressionEntry>,
    ) -> Result<ExpressionProjection, Status> {
        let mut result = ExpressionProjection {
            entries: vec![],
            curves: BTreeMap::new(),
            native_to_runtime: BTreeMap::new(),
            runtime_to_native: vec![],
            disabled: vec![],
        };
        for entry in entries {
            let reason = match &entry.target {
                ExpressionTarget::Unspecified => Some(ExpressionDisabledReason::NeedsConfiguration),
                ExpressionTarget::Unresolved { runtime_id } => {
                    Some(ExpressionDisabledReason::UnresolvedParameter {
                        runtime_id: runtime_id.clone(),
                    })
                }
                ExpressionTarget::Resolved { parameter_id } => {
                    if self.get_parameter(parameter_id).is_none() {
                        return Err(Status::error("MISSING_PARAMETER", &entry.id));
                    }
                    None
                }
            };
            if let Some(reason) = reason {
                result.native_to_runtime.insert(entry.id.clone(), None);
                result.disabled.push(DisabledExpressionEntry {
                    entry_id: entry.id.clone(),
                    reason,
                });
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
