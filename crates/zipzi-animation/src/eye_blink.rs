//! Procedural blink state captured with the motion replay checkpoints.
use crate::parameter_values::{repeat_value, set_value};
use std::collections::BTreeMap;
use zipzi_core::state::DocumentState;

use zipzi_core::function::SourceKind;
pub(crate) use zipzi_eval::parameters::AutoEyeBlink;
pub(crate) trait BlinkStage {
    fn apply(
        &mut self,
        document: &DocumentState,
        parameters: &mut BTreeMap<String, f32>,
        dt: f32,
        trace: Option<&mut crate::FunctionTrace>,
    );
}
impl BlinkStage for AutoEyeBlink {
    fn apply(
        &mut self,
        document: &DocumentState,
        parameters: &mut BTreeMap<String, f32>,
        dt: f32,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) {
        let Some(group) = document.motion_effect("EyeBlink") else {
            return;
        };
        let value = self.sample(dt);
        // The 64-member cap applies to motion effects only.
        for (record, id) in group.all_members() {
            if self.overridden(id) {
                continue;
            }
            let parameter = document.parameter(id).expect("resolved blink member");
            let after = repeat_value(parameter, value).clamp(parameter.minimum, parameter.maximum);
            if let Some(t) = trace.as_deref_mut() {
                t.write(
                    SourceKind::AutoEyeBlink,
                    &group.binding.owner,
                    record,
                    crate::Contribution {
                        before: parameters.get(id).copied(),
                        value: Some(value),
                        after: Some(after),
                        weight: Some(1.),
                        ..Default::default()
                    },
                );
            }
            set_value(parameters, id, after);
        }
    }
}
