use zipzi_animation::MotionPreview;
use zipzi_core::{state::DocumentState, Canvas, Parameter, Vec2};
use zipzi_project::{import_expression3, import_motion3, import_physics3, import_pose3};

pub const DOC: &str = "00000000-0000-4000-8000-000000000d01";
pub const PARAM: &str = "00000000-0000-4000-8000-000000000d02";
pub const MOTION: &str = "00000000-0000-4000-8000-000000000d03";

pub const THIRTY_PHYSICS3: &str = include_str!("../../animation_cpu/thirty.physics3.json");
pub const MINIMAL_POSE3: &str = include_str!("../../animation_cpu/minimal.pose3.json");

pub fn document() -> DocumentState {
    let document =
        DocumentState::new(DOC, Canvas::new(100.0, 100.0, Vec2::default(), 10.0).into()).unwrap();
    let mut document = document.builder();
    document
        .create_parameter(Parameter {
            id: PARAM.into(),
            runtime_id: "ParamX".into(),
            name: "X".into(),
            minimum: 0.0,
            maximum: 1.0,
            default_value: 0.0,
            ..Default::default()
        })
        .unwrap();
    document.freeze().unwrap().state
}

pub const Y: &str = "00000000-0000-4000-8000-000000000e01";
pub const ADD: &str = "00000000-0000-4000-8000-000000000e06";

pub fn combined_cache_document() -> DocumentState {
    use zipzi_core::Part;
    let mut builder = document().builder();
    builder
        .create_parameter(Parameter {
            id: Y.into(),
            runtime_id: "ParamY".into(),
            name: "Y".into(),
            minimum: -1.0,
            maximum: 1.0,
            ..Default::default()
        })
        .unwrap();
    for (id, runtime) in [
        ("00000000-0000-4000-8000-000000000e02", "Part0"),
        ("00000000-0000-4000-8000-000000000e03", "Part1"),
    ] {
        builder
            .create_part(Part {
                id: id.into(),
                runtime_id: runtime.into(),
                name: runtime.into(),
                ..Default::default()
            })
            .unwrap();
    }
    let source = serde_json::json!({"Version":3,"Meta":{"Duration":2,"Fps":30,"Loop":true,
        "AreBeziersRestricted":true,"CurveCount":2,"TotalSegmentCount":3,"TotalPointCount":5,
        "FadeInTime":0,"FadeOutTime":0,"UserDataCount":1,"TotalUserDataSize":4},
        "Curves":[{"Target":"Parameter","Id":"ParamX","Segments":[0,0,0,2,1]},
        {"Target":"PartOpacity","Id":"Part1","Segments":[0,0,2,0.8,1,2,2,0]}],
        "UserData":[{"Time":59.0/60.0,"Value":"tick"}]});
    let mut doc = builder.freeze().unwrap().state;
    doc = import_motion3(&doc, MOTION, "Cache", &source.to_string())
        .unwrap()
        .candidate;
    doc = import_pose3(&doc, "00000000-0000-4000-8000-000000000e04", MINIMAL_POSE3)
        .unwrap()
        .candidate;
    doc = import_physics3(
        &doc,
        "00000000-0000-4000-8000-000000000e05",
        THIRTY_PHYSICS3,
    )
    .unwrap()
    .candidate;
    import_expression3(&doc, ADD, "Add", r#"{"Type":"Live2D Expression","FadeInTime":0.7,"FadeOutTime":0.8,"Parameters":[{"Id":"ParamX","Value":0.2,"Blend":"Add"}]}"#).unwrap().candidate
}

#[derive(Clone)]
pub struct Schedule {
    pub motions: Vec<f32>,
    pub expressions: Vec<f32>,
    pub manual: Option<[f32; 2]>,
}

impl Schedule {
    pub fn reference() -> Self {
        Self {
            motions: vec![0., 2.4],
            expressions: vec![0.2, 1.5],
            manual: Some([1.1, 0.8]),
        }
    }

    pub fn preview(&self, doc: &DocumentState) -> MotionPreview {
        let mut preview = MotionPreview::new(doc);
        for &t in &self.motions {
            preview.schedule_motion(MOTION, t).unwrap();
        }
        for &t in &self.expressions {
            preview.schedule_expression(ADD, t).unwrap();
        }
        if let Some([t, x]) = self.manual {
            preview.schedule_parameter_input(PARAM, t, x).unwrap();
        }
        preview
    }
}
