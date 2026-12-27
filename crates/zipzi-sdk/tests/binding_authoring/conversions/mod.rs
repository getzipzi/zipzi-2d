use super::*;
use zipzi_contract::authoring::BindingAuthoringEdit as E;
use zipzi_core::Transform;

use zipzi_sdk::{
    AxisReduction, ConversionLimits, ParameterRangeEdit, ParameterRangePolicy, ReparentEdit,
    ReparentStrategy,
};
const Q: &str = "00000000-0000-4000-8000-000000000406";
const R: &str = "00000000-0000-4000-8000-000000000407";
const T: &str = "00000000-0000-4000-8000-000000000408";

fn apply(s: &mut AuthoringSession, e: E) -> zipzi_sdk::Publication {
    let p = crate::support::binding(&s, e).unwrap();
    s.publish(p.1).unwrap()
}

fn bound() -> AuthoringSession {
    let mut s = fixture();
    let b = binding(&s);
    s.edit("bind", |e| {
        e.create_parameter(parameter(false))?;
        e.create_binding(b)
    })
    .unwrap();
    s.take_events();
    s
}

fn frame(s: &AuthoringSession, p: f32, q: f32) -> zipzi_core::DrawableFrame {
    crate::support::frame(
        s.snapshot(),
        &[(PARAMETER_ID, p), (Q, q)]
            .into_iter()
            .filter(|(id, _)| s.snapshot().document().parameter(id).cloned().is_some())
            .map(|(id, v)| (id.into(), v))
            .collect(),
    )
    .unwrap()
}

fn grid_roundtrip(s: &AuthoringSession) {
    let saved = crate::support::roundtrip(s.snapshot());
    let restored = saved.document();
    assert_eq!(
        restored.parameter_order(),
        s.snapshot().document().parameter_order()
    );
    for id in restored.parameter_order() {
        assert_eq!(
            restored.character_input(id),
            s.snapshot().document().character_input(id)
        );
    }
    assert_eq!(
        restored.hierarchy_order(),
        s.snapshot().document().hierarchy_order()
    );
    assert_eq!(
        restored.binding(BINDING_ID),
        s.snapshot().document().binding(BINDING_ID)
    );
    assert_eq!(
        restored.mesh(MESH_ID),
        s.snapshot().document().mesh(MESH_ID)
    );
}

fn direction_bone(s: &mut AuthoringSession, scale: f32) {
    s.edit("Direction bone", |e| {
        e.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: R.into(),
                base_angle: 12.0,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: 5.0,
                    y: -3.0,
                    rotation: 23.0,
                    scale_x: scale,
                    scale_y: scale,
                    reflect_x: true,
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )
    })
    .unwrap();
}

fn parent_edit(strategy: ReparentStrategy, parent: &str) -> E {
    E::Reparent(ReparentEdit {
        placement: None,
        sources: vec![MESH_ID.into()],
        parent_id: parent.into(),
        strategy,
        tolerance: 0.001,
        relative_tolerance: 1e-6,
        context: Some(zipzi_sdk::ReparentContext {
            parameter_values: [(PARAMETER_ID.into(), 0.5)].into_iter().collect(),
            parameter_domain: if strategy == ReparentStrategy::PreserveParameterDomain {
                vec![zipzi_core::document::ConversionDomain {
                    parameter_id: PARAMETER_ID.into(),
                    minimum: 0.,
                    maximum: 1.,
                }]
            } else {
                vec![]
            },
            edit_time_seconds: 0.,
        }),
    })
}

mod mesh_grid;
mod parameter_range;
mod reparent;
mod reparent_preservation;
mod validation;
