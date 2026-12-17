//! An independent reference for the two outputs of SmileResponse. The v55
//! project already has the equivalent eye mix and a downstream particle rig.
mod support;

use support::{load_native, prepare};
use zipzi_animation::MotionPreview;
use zipzi_core::{document::ExpressionBlend, function::*, state::DocumentState};

const JOY: &[u8] = include_bytes!("../../../fixtures/function_v3/joy-v55.zipzi");

fn reference(doc: &DocumentState, strength: f32) -> DocumentState {
    prepare(doc, |b| {
        b.edit_function(FunctionEdit::ApplyControl {
            id: "apply-NarrowEyes".into(),
            call: "use-NarrowEyes".into(),
            output: "gain".into(),
            parameter: doc.parameter_by_runtime_id("EyeOpen").unwrap().id.clone(),
            blend: ExpressionBlend::Multiply,
            weight: FunctionValue::Constant {
                unit: Unit::Weight,
                value: strength,
            },
        })
    })
}

#[test]
fn original_joy_eye_mix_reaches_physics_once() {
    let doc = load_native(JOY).unwrap();
    let id = |name: &str| doc.parameter_by_runtime_id(name).unwrap().id.as_str();
    let direct = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl {
            id: "apply-NarrowEyes".into(),
        })
    });
    for (joy, eye, k, expected) in [
        (1., 0.5, 0., 0.5),
        (1., 0.5, 0.5, 0.4),
        (1., 0.5, 1., 0.3),
        (1., 0., 1., 0.),
        (0.5, 0.5, 0.5, 0.45),
    ] {
        let linked = reference(&doc, k);
        let mut a = MotionPreview::new(&linked);
        let mut b = MotionPreview::new(&direct);
        for (preview, value) in [(&mut a, eye), (&mut b, expected)] {
            preview.set_base_parameter(id("EyeOpen"), value).unwrap();
            preview.set_base_parameter(id("Joy"), joy).unwrap();
        }
        for t in [0., 0.5, 1., 0.25, 1.] {
            let frame = a.seek(t).unwrap();
            assert_eq!(frame.parameters[id("EyeOpen")], expected);
            assert_eq!(frame.parameters, b.seek(t).unwrap().parameters);
            if t > 0. {
                assert_eq!(a.physics_snapshot().len(), 1, "at {t}s");
            }
            assert_eq!(a.physics_snapshot(), b.physics_snapshot());
        }
    }
}
