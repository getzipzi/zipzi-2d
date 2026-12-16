//! Framework-style pose fade state on real or virtual Part control parameters.
use std::collections::BTreeMap;

use crate::parameter_values::set_value;
use zipzi_core::document::PosePartRef;
use zipzi_core::state::DocumentState;
use zipzi_core::Parameter;

#[derive(Clone)]
pub(crate) struct PoseRuntime {
    pub(crate) opacities: BTreeMap<String, f32>,
    projection: Option<std::sync::Arc<zipzi_core::state::PoseProjection>>,
}

impl PoseRuntime {
    pub(crate) fn heap_bytes(&self) -> usize {
        use crate::seek_cache::map_bytes;
        map_bytes(&self.opacities)
    }
    pub(crate) fn new(
        document: &DocumentState,
        real: &mut BTreeMap<String, f32>,
        virtual_controls: &mut BTreeMap<String, f32>,
    ) -> Self {
        let mut state = Self {
            projection: None,
            opacities: document
                .part_order()
                .iter()
                .map(|id| (id.clone(), 1.0))
                .collect(),
        };
        state.reset(document, real, virtual_controls);
        state
    }

    pub(crate) fn reset(
        &mut self,
        document: &DocumentState,
        real: &mut BTreeMap<String, f32>,
        virtual_controls: &mut BTreeMap<String, f32>,
    ) {
        self.opacities = document
            .part_order()
            .iter()
            .map(|id| (id.clone(), 1.0))
            .collect();
        virtual_controls.clear();
        self.projection = document
            .pose_projection()
            .expect("validated pose")
            .map(std::sync::Arc::new);
        let Some(pose) = &self.projection else {
            return;
        };
        for group in &pose.groups {
            for (index, entry) in group.entries.iter().enumerate() {
                if let PosePartRef::Resolved { part_id } = &entry.part {
                    self.opacities
                        .insert(part_id.clone(), if index == 0 { 1.0 } else { 0.0 });
                    set_control(
                        document,
                        real,
                        virtual_controls,
                        part_id,
                        if index == 0 { 1.0 } else { 0.0 },
                    );
                    for link in entry.links.iter().flatten() {
                        if let PosePartRef::Resolved { part_id } = &link.target {
                            set_control(document, real, virtual_controls, part_id, 1.0);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn update(
        &mut self,
        document: &DocumentState,
        real: &BTreeMap<String, f32>,
        virtual_controls: &BTreeMap<String, f32>,
        dt: f32,
        coverage: &mut Vec<String>,
        diagnostics: &mut Vec<crate::diagnostics::AnimationIssue>,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) {
        let Some(pose) = document.pose().as_deref() else {
            return;
        };
        let fade = pose.fade_in.unwrap_or(0.5);
        let Some(projection) = &self.projection else {
            return;
        };
        for disabled in &projection.disabled {
            crate::diagnostics::emit(
                crate::diagnostics::pose_issue(&pose.id, &disabled.id, &disabled.reason),
                coverage,
                diagnostics,
            );
        }
        for (group_index, group) in projection.groups.iter().enumerate() {
            if group.entries.is_empty() {
                continue;
            }
            let mut visible = None;
            let mut new_opacity = 1.0;
            for (index, entry) in group.entries.iter().enumerate() {
                let PosePartRef::Resolved { part_id } = &entry.part else {
                    coverage.push(format!(
                        "pose group {group_index} entry {index} has unresolved Part"
                    ));
                    continue;
                };
                if control(document, real, virtual_controls, part_id) > 0.001 {
                    if visible.is_some() {
                        break;
                    }
                    visible = Some(index);
                    if fade == 0.0 {
                        new_opacity = 1.0;
                        continue;
                    }
                    new_opacity = (self.opacities.get(part_id).copied().unwrap_or(1.0)
                        + dt.max(0.0) / fade)
                        .min(1.0);
                }
            }
            let visible = visible.unwrap_or(0);
            if group.entries.iter().all(|entry| match &entry.part {
                PosePartRef::Resolved { part_id } => {
                    control(document, real, virtual_controls, part_id) <= 0.001
                }
                PosePartRef::Unspecified | PosePartRef::Unresolved { .. } => true,
            }) {
                new_opacity = 1.0;
            }
            for (index, entry) in group.entries.iter().enumerate() {
                let PosePartRef::Resolved { part_id } = &entry.part else {
                    continue;
                };
                let previous = self.opacities.get(part_id).copied().unwrap_or(1.0);
                if index == visible {
                    self.opacities.insert(part_id.clone(), new_opacity);
                } else {
                    // Framework's two Phi = 0.5 branches reduce to 1 - newOpacity.
                    let mut alpha = 1.0 - new_opacity;
                    let back = (1.0 - alpha) * (1.0 - new_opacity);
                    if back > 0.15 {
                        alpha = 1.0 - 0.15 / (1.0 - new_opacity);
                    }
                    self.opacities.insert(part_id.clone(), previous.min(alpha));
                }
                if let Some(observer) = trace.as_deref_mut() {
                    observer.write(
                        zipzi_core::function::SourceKind::PoseEntry,
                        &group.id,
                        &entry.id,
                        crate::Contribution {
                            before: Some(previous),
                            value: Some(control(document, real, virtual_controls, part_id)),
                            after: self.opacities.get(part_id).copied(),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        for group in &projection.groups {
            for entry in &group.entries {
                let PosePartRef::Resolved { part_id } = &entry.part else {
                    continue;
                };
                let alpha = self.opacities.get(part_id).copied().unwrap_or(1.0);
                for link in entry.links.iter().flatten() {
                    if let PosePartRef::Resolved { part_id } = &link.target {
                        let previous = self.opacities.insert(part_id.clone(), alpha);
                        if let Some(observer) = trace.as_deref_mut() {
                            observer.write(
                                zipzi_core::function::SourceKind::PoseLink,
                                &group.id,
                                &link.id,
                                crate::Contribution {
                                    before: previous,
                                    value: Some(alpha),
                                    after: Some(alpha),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn real_parameter_for_part<'a>(
    document: &'a DocumentState,
    part_id: &str,
) -> Option<&'a Parameter> {
    let part = document.part(part_id)?;
    document.parameter_by_runtime_id(&part.runtime_id)
}

fn control(
    document: &DocumentState,
    real: &BTreeMap<String, f32>,
    virtual_controls: &BTreeMap<String, f32>,
    part_id: &str,
) -> f32 {
    if let Some(parameter) = real_parameter_for_part(document, part_id) {
        real.get(&parameter.id).copied().unwrap_or(0.0)
    } else {
        virtual_controls.get(part_id).copied().unwrap_or(0.0)
    }
}

fn set_control(
    document: &DocumentState,
    real: &mut BTreeMap<String, f32>,
    virtual_controls: &mut BTreeMap<String, f32>,
    part_id: &str,
    value: f32,
) {
    if let Some(parameter) = real_parameter_for_part(document, part_id) {
        set_value(real, &parameter.id, value);
    } else {
        set_value(virtual_controls, part_id, value);
    }
}
