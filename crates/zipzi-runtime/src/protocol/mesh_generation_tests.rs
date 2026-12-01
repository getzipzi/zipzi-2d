// SPDX-License-Identifier: GPL-3.0-only
// Protocol regression cases from the Editor mesh service.
use super::*;
use serde_json::json;

fn input(stage: &str) -> Value {
    json!({"width": 64, "height": 64, "stage": stage,
            "alpha_hex": (0..4096).map(|i| if (8..56).contains(&(i%64)) && (8..56).contains(&(i/64)) {"ff"} else {"00"}).collect::<String>(),
            "settings": {"edge_spacing": 12., "interior_spacing": 16., "clip_to_image": true}})
}
#[test]
fn remote_stages_and_all_fill_algorithms() {
    let edges = generate(input("edges")).unwrap();
    let original: MeshGeometry = edges;
    for algorithm in [
        "graded_poisson",
        "simple_triangles",
        "adaptive_quadtree",
        "triangle_fractal",
        "contour_paving",
    ] {
        let mut request = input("full");
        request["settings"]["fill_algorithm"] = json!(algorithm);
        let result = generate(request.clone()).unwrap();
        assert_eq!(result, generate(request).unwrap());
        let filled = generate(
            json!({"width":64,"height":64,"stage":"interior", "geometry": original,
                "settings":{"fill_algorithm":algorithm,"interior_spacing":12.}}),
        );
        let geometry = filled.unwrap();
        assert!(geometry.vertex_ids.len() >= original.vertex_ids.len());
        for (i, id) in original.vertex_ids.iter().enumerate() {
            let j = geometry.vertex_ids.iter().position(|v| v == id).unwrap();
            assert_eq!(geometry.positions[j], original.positions[i]);
        }
    }
}
#[test]
fn remote_rejects_invalid_payloads_without_panicking() {
    for patch in [
        json!({"stage":"invalid"}),
        json!({"alpha_hex":""}),
        json!({"width":0}),
        json!({"width":16384}),
        json!({"settings":{"edge_spacing":0.}}),
        json!({"settings":{"fill_algorithm":"unknown"}}),
        json!({"unknown":true}),
    ] {
        let mut request = input("full");
        request
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(generate(request).is_err());
    }
}

#[test]
fn failure_categories_and_minimum_spacing_are_explicit() {
    for field in ["edge_spacing", "interior_spacing"] {
        let mut request = input("full");
        request["settings"][field] = json!(2.);
        assert_eq!(generate(request).unwrap_err().code, "INVALID_ARGUMENT");
    }
    let mut empty = input("full");
    empty["alpha_hex"] = json!("00".repeat(4096));
    assert_eq!(generate(empty).unwrap_err().code, "MESH_EMPTY_FOREGROUND");
    let mut limited = input("full");
    limited["settings"]["max_vertices"] = json!(3);
    assert_eq!(generate(limited).unwrap_err().code, "MESH_GENERATION_LIMIT");
    assert_eq!(
        mesh_failure(MeshError::Geometry("invalid raster contour")).code,
        "MESH_GENERATION_FAILED"
    );
}
