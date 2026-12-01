use super::*;

#[test]
fn precise_numbers_roundtrip_without_f32_conversion_and_reject_nonfinite_input() -> Result<()> {
    let spec = deformer::ORIGIN_X;
    let x = 10_000_000.123_456_79;
    let value = PropertyValue::Double(x);
    assert_eq!(spec.parse(&value.text())?, value);
    assert_eq!(spec.decode(&value.json())?, value);
    assert_eq!(
        spec.read(&serde_json::json!({"rotation":{"pose":{"origin":{"x":x}}}}))?,
        value
    );
    for invalid in ["NaN", "inf", "-inf"] {
        assert!(spec.parse(invalid).is_err());
    }
    Ok(())
}

#[test]
fn same_field_name_uses_object_local_paths_and_distinct_keys() -> Result<()> {
    const PART_ENABLED: PropertySpec =
        PropertySpec::new(ObjectKind::Part, "enabled", "enabled", PropertyType::Bool);
    const MESH_ENABLED: PropertySpec = PropertySpec::new(
        ObjectKind::Mesh,
        "enabled",
        "appearance.enabled",
        PropertyType::Bool,
    );
    let mut payload = serde_json::json!({
        "enabled": true,
        "appearance": { "enabled": false, "opacity": 0.5 }
    });
    assert_eq!(PART_ENABLED.key.name(), MESH_ENABLED.key.name());
    assert_ne!(PART_ENABLED.key, MESH_ENABLED.key);
    let values: PropertyValues = [
        (PART_ENABLED.key, PART_ENABLED.read(&payload)?),
        (MESH_ENABLED.key, MESH_ENABLED.read(&payload)?),
    ]
    .into();
    assert_eq!(values.len(), 2);
    assert_eq!(values[&PART_ENABLED.key], PropertyValue::Bool(true));
    assert_eq!(values[&MESH_ENABLED.key], PropertyValue::Bool(false));
    MESH_ENABLED.write(&mut payload, &PropertyValue::Bool(true))?;
    PART_ENABLED.write(&mut payload, &PropertyValue::Bool(false))?;
    assert_eq!(
        payload,
        serde_json::json!({
            "enabled": false, "appearance": { "enabled": true, "opacity": 0.5 }
        })
    );
    assert!(
        MESH_ENABLED
            .write(&mut payload, &PropertyValue::Text("bad".into()))
            .is_err()
    );
    Ok(())
}

#[test]
fn field_policies_and_dependency_groups_are_owned_by_descriptors() -> Result<()> {
    let field = PropertySpec::new(
        ObjectKind::Part,
        "custom",
        "metadata.custom",
        PropertyType::Text,
    )
    .trimmed()
    .allow_empty();
    assert_eq!(
        field.parse("  value  ")?,
        PropertyValue::Text("value".into())
    );
    assert_eq!(field.parse("  ")?, PropertyValue::Text(String::new()));
    assert!(part::NAME.parse("  ").is_err());
    assert_eq!(
        part::NAME.parse("  value  ")?,
        PropertyValue::Text("  value  ".into())
    );
    assert!(parameter::MINIMUM.same_group(&parameter::MAXIMUM));
    assert!(!parameter::NAME.same_group(&parameter::RUNTIME_ID));
    assert!(!parameter::NAME.same_group(&part::NAME));
    let foreign_range = PropertySpec::new(
        ObjectKind::Mesh,
        "minimum",
        "range.minimum",
        PropertyType::Float,
    )
    .grouped("range");
    assert!(!parameter::MINIMUM.same_group(&foreign_range));
    Ok(())
}

#[test]
fn object_schemas_have_unique_keys_and_paths_in_their_own_namespace() {
    use ObjectKind::*;
    for kind in [
        Document,
        Part,
        Mesh,
        Deformer,
        Offscreen,
        Parameter,
        ParameterGroup,
        Glue,
        Motion,
        Expression,
        Texture,
    ] {
        let fields = property_specs(kind);
        let mut keys = std::collections::HashSet::new();
        let mut paths = std::collections::HashSet::new();
        for spec in fields {
            assert_eq!(spec.key.object_kind(), kind);
            assert!(keys.insert(spec.key), "duplicate key {:?}", spec.key);
            assert!(paths.insert(spec.path), "duplicate path {}", spec.path);
            assert!(!spec.key.name().is_empty());
            assert!(spec.path.split('.').all(|segment| !segment.is_empty()));
        }
    }
}

#[test]
fn continuous_fields_keep_their_declared_writes_and_consumers() {
    use crate::PanelKind::*;
    use PreviewRefresh::Panels;
    use PropertyWrite::*;
    for (field, write, refresh) in [
        (deformer::COLUMNS, FromBaseline, Panels(&[Keyforms])),
        (deformer::BEZIER_ROWS, FromBaseline, Panels(&[Keyforms])),
        (part::OPACITY, FromBaseline, Panels(&[Keyforms])),
        (
            glue::INTENSITY,
            FromBaseline,
            Panels(&[Glue, Keyforms, BlendShapes]),
        ),
        (mesh::OPACITY, ScalarPatch, Panels(&[])),
        (
            mesh::DRAW_ORDER,
            ScalarPatch,
            Panels(&[DrawOrder, Keyforms]),
        ),
        (
            parameter::MINIMUM,
            ScalarPatch,
            Panels(&[Parameters, Keyforms]),
        ),
        (document::PADDING_PIXELS, ScalarPatch, Panels(&[])),
        (
            motion::FPS,
            ScalarPatch,
            Panels(&[AnimationMotions, AnimationTimeline]),
        ),
        (
            expression::FADE_IN,
            ScalarPatch,
            Panels(&[AnimationExpressions]),
        ),
        (
            animation_entry::VALUE,
            ExpressionEntry,
            Panels(&[AnimationExpressions]),
        ),
        (
            animation_entry::REG_FADE_OUT,
            MotionRegistration,
            Panels(&[AnimationMotions]),
        ),
        (physics::RADIUS, Physics, Panels(&[AnimationPhysics])),
        (SLOT_DRAW_ORDER, FromBaseline, Panels(&[DrawOrder])),
        (bone::ROTATION, BoneKeyformPose, PreviewRefresh::Bone),
    ] {
        let mut key = field.key;
        if field.indexed {
            key = key.at(3);
        }
        assert_eq!(
            property_spec(key).unwrap().preview,
            Some(PropertyPreview::Object(write, refresh)),
            "{key:?}"
        );
    }
    assert_eq!(mesh::NAME.preview, None);
    assert_eq!(SLOT_PLACEHOLDER.preview, None);
}

#[test]
fn only_pose_fields_written_to_a_bone_keyform_use_the_keyform_preview() {
    let mut patch = PropertyPatch {
        scope: PropertyScope::Object,
        expected: PropertyValues::new(),
        changes: [(bone::X.key, PropertyValue::Float(2.))].into(),
    };
    assert_eq!(patch.preview_write(), Some(PropertyWrite::FromBaseline));
    patch.scope = PropertyScope::BoneKeyform {
        binding: "binding".into(),
        samples: vec!["sample".into()],
    };
    assert_eq!(patch.preview_write(), Some(PropertyWrite::BoneKeyformPose));
    patch.changes = [(bone::LENGTH.key, PropertyValue::Float(2.))].into();
    assert_eq!(patch.preview_write(), Some(PropertyWrite::FromBaseline));
}
