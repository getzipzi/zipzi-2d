//! Framework-style pose fade state on real or virtual Part control parameters.
use std::collections::BTreeMap;

use crate::parameter_values::set_value;
use zipzi_core::document::PosePartRef;
use zipzi_core::state::DocumentState;

#[derive(Clone)]
pub(crate) struct PoseRuntime {
    pub(crate) opacities: BTreeMap<String, f32>,
    projection: Option<std::sync::Arc<zipzi_core::state::PoseProjection>>,
}

impl PoseRuntime {
    pub(crate) fn capture(&mut self, live: &Self) {
        crate::parameter_values::copy_values(&mut self.opacities, &live.opacities);
        self.projection.clone_from(&live.projection);
    }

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
            diagnostics.push(crate::diagnostics::pose_issue(
                &pose.id,
                &disabled.id,
                &disabled.reason,
            ));
        }
        zipzi_eval::parameters::pose(
            &projection.groups,
            &mut self.opacities,
            fade,
            dt,
            |part| control(document, real, virtual_controls, part),
            |link, group, id, before, value, after| {
                if let Some(observer) = trace.as_deref_mut() {
                    use zipzi_core::function::SourceKind;
                    observer.write(
                        if link {
                            SourceKind::PoseLink
                        } else {
                            SourceKind::PoseEntry
                        },
                        group,
                        id,
                        crate::Contribution {
                            before,
                            value: Some(value),
                            after: Some(after),
                            ..Default::default()
                        },
                    );
                }
            },
        );
    }
}

fn control(
    document: &DocumentState,
    real: &BTreeMap<String, f32>,
    virtual_controls: &BTreeMap<String, f32>,
    part_id: &str,
) -> f32 {
    if let Some(parameter) = document.real_parameter_for_part(part_id) {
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
    if let Some(parameter) = document.real_parameter_for_part(part_id) {
        set_value(real, &parameter.id, value);
    } else {
        set_value(virtual_controls, part_id, value);
    }
}
