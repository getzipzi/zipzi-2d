use super::*;
use zipzi_core::{DrawableFrame, PreviewValues};

pub const SINGLE: &[u8] = include_bytes!("../../../../fixtures/function_v2/single-v53.zipzi");
pub const SHARED: &[u8] = include_bytes!("../../../../fixtures/function_v2/shared-v53.zipzi");
pub const CAT: &[u8] = include_bytes!("../../../../fixtures/function_v2/cat-v53.zipzi");
pub const FACE: &[u8] = include_bytes!("../../../../fixtures/function_v2/face-v53.zipzi");

#[test]
fn v53_source_identity_and_key_aliases() {
    let idle = "440fc326-bb8d-4cb9-a885-becc3f56bca9";
    let happy = "30000000-0000-4000-8000-000000000099";
    let definition = "curve/52011fd9-93bd-4e7b-8f53-43ba4bbb47dd";
    for bytes in [SINGLE, SHARED, CAT] {
        let base = load_native_with_resources(bytes).unwrap();
        assert_eq!(base.document_version, 53);
        let doc = base.document;
        let source = doc.motion_source(idle).unwrap();
        assert_eq!(
            source.curves.iter().next().unwrap().call.function_id,
            definition
        );
        let track = &doc.motion(idle).unwrap().tracks[0];
        if bytes == CAT {
            assert_eq!(doc.mesh_order().len(), 34);
            assert_eq!(
                track
                    .segments
                    .iter()
                    .map(|s| (s.end.time, s.end.value))
                    .collect::<Vec<_>>(),
                [(0.8, 1.), (1., 0.), (1.2, 1.), (2., 1.)]
            );
        } else {
            assert_eq!(track.initial.id, "fb363160-23dd-4658-95d0-297a8769cdab");
        }
        if bytes != SINGLE {
            assert_eq!(
                doc.motion_source(happy)
                    .unwrap()
                    .curves
                    .iter()
                    .next()
                    .unwrap()
                    .call
                    .function_id,
                definition
            );
            assert_ne!(
                track.initial.id,
                doc.motion(happy).unwrap().tracks[0].initial.id
            );
        }
    }
}

#[test]
fn v53_bilinear_face() {
    let base = load_native_with_resources(FACE).unwrap();
    assert_eq!(base.document_version, 53);
    let doc = base.document;
    let mut frame = DrawableFrame::default();
    for x in [-30., 0., 15., 30.] {
        for y in [-30., 0., 15., 30.] {
            let preview = PreviewValues::from([
                ("54000000-0000-0000-0000-000000000001".to_owned(), x),
                ("54000000-0000-0000-0000-000000000002".to_owned(), y),
            ]);
            assert!(zipzi_core::evaluate_frame(&doc, &preview, &mut frame).is_ok());
            assert_eq!(
                frame.drawables[0].opacity,
                1. - x.max(0.) * y.max(0.) / 900.
            );
        }
    }
}
