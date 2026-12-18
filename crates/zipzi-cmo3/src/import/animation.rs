use super::{
    archive,
    graph::{Graph, Node},
    invalid, Result,
};
use std::collections::{BTreeMap, BTreeSet};
use zipzi_core::document::MotionClipEditing;
use zipzi_core::document::MotionCurve;
use zipzi_core::{
    document::{
        ExpressionAsset, ExpressionBlend, ExpressionEntry, ExpressionTarget, MotionClip,
        MotionEvent, MotionGroup, MotionKey, MotionPoint, MotionRegistration, MotionSegment,
        MotionTrack, MotionTrackTarget,
    },
    state::DocumentState,
};
pub(super) fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn xml(bytes: &[u8], workspace: usize) -> Result<String> {
    let files = archive::read_limited(bytes, workspace / 4)?;
    let source = files
        .get("main.xml")
        .ok_or_else(|| invalid("CAN3 missing main.xml"))?;
    super::workspace::check_xml(source, &files, workspace, "CAN3")?;
    String::from_utf8(
        files
            .get("main.xml")
            .ok_or_else(|| invalid("CAN3 missing main.xml"))?
            .clone(),
    )
    .map_err(|e| invalid(e.to_string()))
}
pub fn paths(bytes: &[u8]) -> Result<Vec<String>> {
    paths_with_budget(bytes, usize::MAX)
}
pub fn paths_with_budget(bytes: &[u8], workspace: usize) -> Result<Vec<String>> {
    let xml = xml(bytes, workspace)?;
    let parsed = roxmltree::Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
    let g = Graph::new(&parsed)?;
    let mut paths = BTreeSet::new();
    for n in parsed
        .descendants()
        .filter(|n| n.has_tag_name("CResource_Linked_Model") && n.attribute("xs.ref").is_none())
    {
        let file = g.req(n, "srcFile")?;
        let path = file
            .attribute("path")
            .or(file.text())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| invalid("CAN3 has no associated model path"))?;
        paths.insert(path.into());
    }
    if paths.is_empty() {
        return Err(invalid("CAN3 has no associated CMO3"));
    }
    Ok(paths.into_iter().collect())
}
pub fn read(bytes: &[u8], document: &DocumentState) -> Result<DocumentState> {
    read_with_budget(bytes, document, usize::MAX)
}
pub fn read_with_budget(
    bytes: &[u8],
    document: &DocumentState,
    workspace: usize,
) -> Result<DocumentState> {
    let xml = xml(bytes, workspace)?;
    let parsed = roxmltree::Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
    let g = Graph::new(&parsed)?;
    let root = parsed
        .root_element()
        .children()
        .find(|n| n.has_tag_name("main"))
        .and_then(|n| n.first_element_child())
        .ok_or_else(|| invalid("CAN3 missing animation root"))?;
    let root = g.resolve(root)?;
    if !root.has_tag_name("CAnimation") {
        return Err(invalid("Expected CAN3 animation"));
    }
    let groups = motion_groups(&g, root)?;
    let registered: BTreeSet<_> = groups
        .iter()
        .flat_map(|group| group.entries.iter().map(|entry| entry.clip_id.as_str()))
        .collect();
    let mut clips = Vec::new();
    let mut step_budget = (workspace / 512).min(10_000_000);
    for scene in g.list(root, "_scenes")? {
        let scene_id = g.guid(scene, "guid")?;
        let info = g.req(scene, "movieInfo")?;
        let fps: f32 = g.number(info, "fps")?;
        if !fps.is_finite() || fps <= 0. {
            return Err(invalid("Invalid CAN3 FPS"));
        }
        let duration_frames: f32 = g.number(info, "duration")?;
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        let mut other_animation = false;
        let mut expression_scene = false;
        let mut expression_version_3 = false;
        let mut has_model = false;
        let mut skeletal = None;
        let mut expression_operations = BTreeMap::new();
        for source in g.list(g.req(scene, "trackSourceSet")?, "_sources")? {
            if source.has_tag_name("CMvTrack_Group_Source") {
                continue;
            }
            if !source.has_tag_name("CMvTrack_Live2DModel_Source") {
                return Err(invalid(format!(
                    "Unsupported CAN3 track {}",
                    source.tag_name().name()
                )));
            }
            if std::mem::replace(&mut has_model, true) {
                return Err(invalid(
                    "Multiple model instances in a CAN3 scene are not supported",
                ));
            }
            if g.optional::<i32>(source, "start", 0)? != 0
                || g.optional::<i32>(source, "internalOffset", 0)? != 0
                || g.optional(source, "isRepeat", false)?
            {
                return Err(invalid(
                    "CAN3 model track offsets or repetition are not supported",
                ));
            }
            if let Some(forms) = g.field(source, "formAnimationSet")? {
                skeletal = super::form_animation::read(&g, forms, document, fps)?.map(|channels| {
                    zipzi_core::skeleton::SkeletalMotion {
                        binding_name: scene_id.clone(),
                        channels: channels.into(),
                    }
                });
                other_animation |= skeletal.is_some();
            }
            let step_settings = super::frame_step::Settings::read(&g, source)?;
            if skeletal.is_some() && step_settings.active() {
                return Err(invalid(
                    "Model Frame Step with CAN3 Form Animation is not supported",
                ));
            }
            other_animation |= step_settings.active();
            let first_track = tracks.len();
            // Inspect all channels, including preview transforms not mapped to
            // runtime motion tracks. An animated layout is not an expression.
            for effect in [
                "keyParamEffect",
                "partsVisibleEffect",
                "eyeBlinkEffect",
                "lipSyncEffect",
                "visualEffect",
            ] {
                if let Some(effect) = g.field(source, effect)? {
                    for attr in g.list(effect, "attrList")? {
                        if !g.optional(attr, "isActive", true)? {
                            continue;
                        }
                        for data in ["valueData", "valueDataXY"] {
                            if let Some(sequence) = g.field(attr, data)? {
                                let points = g.list(sequence, "points")?;
                                other_animation |= points.len() > 1;
                                if let Some(point) = points.first() {
                                    let anchor = g.field(*point, "anchor")?.unwrap_or(*point);
                                    other_animation |= g.optional::<f32>(anchor, "pos", 0.)? != 0.;
                                }
                            }
                        }
                    }
                }
            }
            for (effect, parameter) in [("keyParamEffect", true), ("partsVisibleEffect", false)] {
                let Some(effect) = g.field(source, effect)? else {
                    continue;
                };
                for attr in g.list(effect, "attrList")? {
                    if !g.optional(attr, "isActive", true)? {
                        continue;
                    }
                    let sequence = g.req(attr, "valueData")?;
                    let operation = g
                        .field(attr, "optionParam")?
                        .map(|options| g.field(options, crate::expression_semantics::KEY))
                        .transpose()?
                        .flatten()
                        .map(|value| {
                            serde_json::from_str::<crate::expression_semantics::Entry>(
                                value.text().unwrap_or(""),
                            )
                            .map_err(|error| {
                                invalid(format!("Invalid CAN3 expression operation: {error}"))
                            })
                        })
                        .transpose()?;
                    let unkeyed = g.list(sequence, "points")?.is_empty();
                    // An unkeyed Part still has a scene-local initial value.
                    // Only the untouched default (fully visible) can be omitted.
                    if unkeyed && !parameter && g.number::<f32>(sequence, "baseValue")? == 1. {
                        continue;
                    }
                    let guid = g.guid(attr, "guid")?;
                    let target = if parameter {
                        let parameter = document.parameter(&guid).ok_or_else(|| {
                            invalid(format!(
                                "CAN3 parameter identity does not match CMO3: {guid}"
                            ))
                        })?;
                        // Untouched attributes repeat the model default. An
                        // edited baseValue is a real initial override even
                        // when the source contains no explicit key at all.
                        if unkeyed
                            && operation.is_none()
                            && g.number::<f32>(sequence, "baseValue")? == parameter.default_value
                        {
                            continue;
                        }
                        MotionTrackTarget::Property {
                            key: zipzi_core::function::PropertyKey::Parameter { parameter: guid },
                        }
                    } else {
                        if document.part(&guid).is_none() {
                            return Err(invalid(format!(
                                "CAN3 Part identity does not match CMO3: {guid}"
                            )));
                        }
                        MotionTrackTarget::Property {
                            key: zipzi_core::function::PropertyKey::PartOpacity { part: guid },
                        }
                    };
                    if let Some(operation) = operation {
                        let MotionTrackTarget::Property {
                            key:
                                zipzi_core::function::PropertyKey::Parameter {
                                    parameter: parameter_id,
                                },
                        } = &target
                        else {
                            return Err(invalid(
                                "Expression operation is attached to a non-parameter channel",
                            ));
                        };
                        if expression_operations
                            .insert(parameter_id.clone(), operation)
                            .is_some()
                        {
                            return Err(invalid("Duplicate CAN3 expression operation"));
                        }
                    }
                    tracks.push(track(&g, attr, target, fps)?);
                }
            }
            // Model-level animation effects have explicit runtime targets.
            for (name, target) in [("eyeBlinkEffect", "EyeBlink"), ("lipSyncEffect", "LipSync")] {
                if let Some(effect) = g.field(source, name)? {
                    for attr in g.list(effect, "attrList")? {
                        if g.field(attr, "valueData")?.is_some()
                            && !g.list(g.req(attr, "valueData")?, "points")?.is_empty()
                        {
                            tracks.push(track(
                                &g,
                                attr,
                                MotionTrackTarget::Model {
                                    runtime_id: target.into(),
                                },
                                fps,
                            )?);
                        }
                    }
                }
            }
            if let Some(effect) = g.field(source, "visualEffect")? {
                for attr in g.list(effect, "attrList")? {
                    if g.runtime(attr)? == "opacity" {
                        if let Some(options) = g.field(attr, "optionParam")? {
                            expression_scene =
                                g.optional(options, crate::expression_semantics::SCENE_KEY, false)?;
                            expression_version_3 = g
                                .field(options, crate::expression_semantics::EXP3_VERSION_KEY)?
                                .is_some_and(|node| node.text() == Some("3"));
                        }
                        let sequence = g.req(attr, "valueData")?;
                        if g.list(sequence, "points")?.is_empty()
                            && g.number::<f32>(sequence, "baseValue")? == 1.
                        {
                            continue;
                        }
                        let t = track(
                            &g,
                            attr,
                            MotionTrackTarget::Property {
                                key: zipzi_core::function::PropertyKey::ModelOpacity,
                            },
                            fps,
                        )?;
                        tracks.push(t);
                    }
                }
            }
            if let Some(data) = g.field(source, "userData")? {
                for entry in data.children().filter(|n| n.is_element()) {
                    let frame: f32 = g.number(entry, "key")?;
                    events.push(MotionEvent {
                        id: id(),
                        time: frame / fps,
                        value: g.text(entry, "value")?,
                        extensions: Default::default(),
                        skeletal: None,
                    });
                }
            }
            for track in &mut tracks[first_track..] {
                step_settings.apply(
                    track,
                    document,
                    fps,
                    g.optional(info, "isBezierRestricted", false)?,
                    &mut step_budget,
                )?;
            }
        }
        let fade = |name| -> Result<Option<f32>> {
            let value: f32 = g.optional(info, name, -1.)?;
            Ok((value >= 0.).then_some(value / 1000.))
        };
        clips.push((
            MotionClip {
                track_order: Vec::new(),
                id: scene_id,
                name: g.text(scene, "sceneName")?,
                duration: duration_frames / fps,
                fps,
                looping: g.optional(info, "isLoopMotion", false)?,
                restricted_beziers: g.optional(info, "isBezierRestricted", false)?,
                fade_in: fade("fadeInMSec")?,
                fade_out: fade("fadeOutMSec")?,
                tracks: tracks.into(),
                events: events.into(),
                extensions: Default::default(),
                meta_extensions: Default::default(),
                opaque_source_ids: None,
                opaque_source_content_hash: None,
                skeletal,
            },
            other_animation,
            expression_scene,
            expression_version_3,
            expression_operations,
        ));
    }
    // The final freeze validates motions and the source scenes retained in expressions.
    let mut candidate = document.builder();
    for (
        mut clip,
        other_animation,
        expression_scene,
        expression_version_3,
        expression_operations,
    ) in clips
    {
        clip.preserve_source_key_range();
        let edit = if !registered.contains(clip.id.as_str())
            && !other_animation
            && is_expression_scene(&clip, expression_scene)
        {
            let mut expression = ExpressionAsset {
                id: clip.id.clone(),
                name: clip.name.clone(),
                file_type: Some("Live2D Expression".into()),
                fade_in: clip.fade_in,
                fade_out: clip.fade_out,
                entries: clip
                    .tracks
                    .iter()
                    .filter(|track| {
                        matches!(
                            track.target,
                            MotionTrackTarget::Property {
                                key: zipzi_core::function::PropertyKey::Parameter { .. }
                            }
                        )
                    })
                    .map(|track| {
                        let MotionTrackTarget::Property {
                            key:
                                zipzi_core::function::PropertyKey::Parameter {
                                    parameter: parameter_id,
                                },
                        } = &track.target
                        else {
                            unreachable!();
                        };
                        let default = candidate.parameter(parameter_id).unwrap().default_value;
                        if let Some(operation) = expression_operations.get(parameter_id) {
                            return operation.restore(parameter_id, default, track.initial.value);
                        }
                        Ok(ExpressionEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            target: ExpressionTarget::Resolved {
                                parameter_id: parameter_id.clone(),
                            },
                            value: track.initial.value - default,
                            blend: Some(ExpressionBlend::Add),
                            extensions: Default::default(),
                        })
                    })
                    .collect::<Result<Vec<_>>>()?,
                extensions: Default::default(),
                source_scene: Some(clip.into()),
                opaque_source_ids: None,
                opaque_source_content_hash: None,
            };
            if expression_version_3 {
                expression
                    .extensions
                    .insert("Version".into(), serde_json::json!(3));
            }
            candidate.create_expression(expression)
        } else {
            candidate.create_authored_motion(clip)
        };
        edit.map_err(|s| invalid(format!("{}: {}", s.code, s.message)))?;
    }
    if !groups.is_empty() {
        let mut combined = candidate.motion_groups().to_vec();
        combined.extend(groups);
        let grouped: BTreeSet<_> = combined
            .iter()
            .flat_map(|g| g.entries.iter().map(|e| e.clip_id.as_str()))
            .collect();
        let roots = candidate
            .motion_roots()
            .iter()
            .filter(|e| !grouped.contains(e.clip_id.as_str()))
            .cloned()
            .collect();
        candidate
            .set_motion_roots(roots)
            .map_err(|s| invalid(s.message))?;
        candidate
            .set_motion_groups(combined)
            .map_err(|s| invalid(s.message))?;
    }
    Ok(candidate
        .freeze()
        .map_err(|s| invalid(format!("{}: {}", s.code, s.message)))?
        .state)
}

fn motion_groups(g: &Graph<'_>, root: Node<'_>) -> Result<Vec<MotionGroup>> {
    let Some(settings) = g.field(root, "sceneBlendingSettings")? else {
        return Ok(Vec::new());
    };
    let mut groups = Vec::new();
    let mut seen = BTreeSet::new();
    for playlist in g.list(settings, "playlists")? {
        let guid = g.guid(playlist, "guid")?;
        if !guid.starts_with(crate::can3::MOTION_GROUP_PLAYLIST_PREFIX) {
            continue;
        }
        if uuid::Uuid::parse_str(&guid).is_err() || !seen.insert(guid) {
            return Err(invalid(
                "Invalid or duplicate motion group playlist identity",
            ));
        }
        let mut entries = Vec::new();
        for item in g.list(playlist, "list")? {
            if !item.has_tag_name("PlaylistItemData") {
                return Err(invalid("Unsupported motion group playlist item"));
            }
            entries.push(MotionRegistration {
                id: uuid::Uuid::new_v4().to_string(),
                clip_id: g.guid(item, "guid")?,
                fade_in: None,
                fade_out: None,
                sound: None,
                extensions: Default::default(),
            });
        }
        groups.push(MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: g.text(playlist, "name")?,
            entries,
        });
    }
    Ok(groups)
}

// Duration and names do not classify scenes. One initial key is a static pose;
// even an identical second key is authored animation and remains a motion.
// Initial part visibility is scene setup, retained in source-scene metadata.
fn is_expression_scene(clip: &MotionClip, explicitly_marked: bool) -> bool {
    clip.events.is_empty()
        && (explicitly_marked
            || clip.tracks.iter().any(|track| {
                matches!(
                    track.target,
                    MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::Parameter { .. }
                    }
                )
            }))
        && clip
            .tracks
            .iter()
            .all(|track| track.initial.time == 0. && track.segments.is_empty())
}
fn track(
    g: &Graph<'_>,
    attribute: Node<'_>,
    target: MotionTrackTarget,
    fps: f32,
) -> Result<MotionTrack> {
    let sequence = g.req(attribute, "valueData")?;
    let points = g.list(sequence, "points")?;
    let curves = g.list(sequence, "curveTypes")?;
    let key = |n| -> Result<MotionKey> {
        let n = g.req(n, "anchor")?;
        Ok(MotionKey {
            id: id(),
            time: g.number::<f32>(n, "pos")? / fps,
            value: g.number(n, "doubleValue")?,
        })
    };
    let control = |n, name| -> Result<MotionPoint> {
        let n = g.req(n, name)?;
        let frame = g.number::<f32>(n, "posF")?;
        Ok(MotionPoint {
            time: frame / fps,
            value: g.number(n, "doubleValue")?,
        })
    };
    let initial = if let Some(first) = points.first() {
        key(*first)?
    } else {
        MotionKey {
            id: id(),
            time: 0.,
            value: g.number(sequence, "baseValue")?,
        }
    };
    let mut segments = Vec::new();
    for (index, pair) in points.windows(2).enumerate() {
        let end = key(pair[1])?;
        let mode = curves
            .get(index)
            .and_then(|n| n.attribute("v"))
            .unwrap_or("SMOOTH");
        segments.push(match mode {
            "LINEAR" => MotionSegment::new(end, MotionCurve::Linear {}),
            "STEP" => MotionSegment::new(end, MotionCurve::Stepped {}),
            "INVERSE_STEP" => MotionSegment::new(end, MotionCurve::InverseStepped {}),
            "SMOOTH" | "BEZIER" => MotionSegment::new(
                end,
                MotionCurve::Bezier {
                    control1: control(pair[0], "next")?,
                    control2: control(pair[1], "prev")?,
                    preset: None,
                },
            ),
            _ => return Err(invalid(format!("Unsupported CAN3 curve type {mode}"))),
        });
    }
    let fade = |name| -> Result<Option<f32>> {
        if let Some(options) = g.field(attribute, "optionParam")? {
            if let Some(n) = g.field(options, name)? {
                let value: f32 = super::graph::parse(n.text().unwrap_or(""))?;
                let fade = (value >= 0.).then_some(value / 1000.);
                // Expression source scenes are serialized before final validation.
                if fade.is_some_and(|fade| !fade.is_finite()) {
                    return Err(invalid(format!("INVALID_MOTION_FADE: {name}")));
                }
                return Ok(fade);
            }
        }
        Ok(None)
    };
    Ok(MotionTrack {
        id: id(),
        target,
        initial,
        segments: segments.into(),
        fade_in: fade("KEY_ATTR_FADE_IN")?,
        fade_out: fade("KEY_ATTR_FADE_OUT")?,
        extensions: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_expression_scene_restores_operations_with_a_new_guid() {
        let parameter = id();
        let original_scene = id();
        let copied_scene = id();
        let mut base = DocumentState::new(&id(), zipzi_core::ModelSetup::default().into())
            .unwrap()
            .builder();
        assert!(base
            .create_parameter(zipzi_core::Parameter {
                id: parameter.clone(),
                runtime_id: "P".into(),
                name: "P".into(),
                default_value: 0.5,
                ..Default::default()
            })
            .is_ok());
        let entries = vec![ExpressionEntry {
            id: uuid::Uuid::new_v4().to_string(),
            target: ExpressionTarget::Resolved {
                parameter_id: parameter,
            },
            blend: Some(ExpressionBlend::Multiply),
            value: -5.,
            extensions: Default::default(),
        }];
        let mut source = base.clone();
        assert!(source
            .create_expression(ExpressionAsset {
                id: original_scene.clone(),
                name: "Expression".into(),
                file_type: None,
                fade_in: None,
                fade_out: None,
                entries: entries.clone(),
                extensions: Default::default(),
                source_scene: None,
                opaque_source_ids: None,
                opaque_source_content_hash: None,
            })
            .is_ok());
        let artifact = crate::encode_can3(&source.preview().unwrap(), &Default::default()).unwrap();
        let archive = super::super::archive::read(&artifact.bytes).unwrap();
        let xml = std::str::from_utf8(&archive["main.xml"]).unwrap();
        // A native copy changes the scene identity but retains attribute options.
        let xml = xml.replace(
            &format!("uuid=\"{original_scene}\""),
            &format!("uuid=\"{copied_scene}\""),
        );
        let bytes = crate::caff::encode(Vec::new(), xml.as_bytes(), 0).unwrap();
        let reopened = base.clone();
        let base = read(&bytes, &base.preview().unwrap()).unwrap();
        assert_eq!(base.expression_order(), [copied_scene.clone()]);
        use zipzi_core::document::ExpressionEntryFields;
        let copied = &base.expression(&copied_scene).unwrap().entries;
        assert_ne!(copied[0].id, entries[0].id);
        assert_eq!(
            ExpressionEntryFields::from(&copied[0]),
            ExpressionEntryFields::from(&entries[0])
        );
        // Re-export must attach the operations to the new identity as well.
        let bytes = crate::encode_can3(&base, &Default::default())
            .unwrap()
            .bytes;
        let reopened = read(&bytes, &reopened.preview().unwrap()).unwrap();
        assert_eq!(
            ExpressionEntryFields::from(&reopened.expression(&copied_scene).unwrap().entries[0]),
            ExpressionEntryFields::from(&entries[0])
        );
    }

    #[test]
    fn unkeyed_parameter_base_value_imports_as_an_additive_expression() {
        let parameter = "ca030001-0000-4000-8000-000000000001";
        let scene = "ca030001-0000-4000-8000-000000000002";
        let xml = format!(
            r#"<root><main><CAnimation>
          <carray_list xs.n="_scenes"><CSceneSource>
            <CSceneGuid xs.n="guid" uuid="{scene}"/>
            <s xs.n="sceneName">Unkeyed pose</s>
            <CMvMovieInfo xs.n="movieInfo"><d xs.n="fps">30</d><i xs.n="duration">8</i></CMvMovieInfo>
            <CTrackSourceSet xs.n="trackSourceSet"><carray_list xs.n="_sources">
              <CMvTrack_Live2DModel_Source><CMvEffect_Live2DParameter xs.n="keyParamEffect">
                <carray_list xs.n="attrList"><CMvAttrF>
                  <CParameterGuid xs.n="guid" uuid="{parameter}"/>
                  <CMutableSequence xs.n="valueData"><d xs.n="baseValue">0.7</d><array xs.n="points"/></CMutableSequence>
                </CMvAttrF></carray_list>
              </CMvEffect_Live2DParameter></CMvTrack_Live2DModel_Source>
            </carray_list></CTrackSourceSet>
          </CSceneSource></carray_list>
        </CAnimation></main></root>"#
        );
        let bytes = crate::caff::encode(Vec::new(), xml.as_bytes(), 0).unwrap();
        let mut document = DocumentState::new(
            &id(),
            zipzi_core::Canvas::new(100., 100., zipzi_core::Vec2::new(0., 0.), 1.).into(),
        )
        .unwrap()
        .builder();
        assert!(document
            .create_parameter(zipzi_core::Parameter {
                id: parameter.into(),
                runtime_id: "ParamX".into(),
                name: "X".into(),
                default_value: 0.5,
                ..Default::default()
            })
            .is_ok());
        let base = document.freeze().unwrap().state;
        let document = read(&bytes, &base).unwrap();
        assert!(document.motion_order().is_empty());
        let expression = document.expression(scene).unwrap().clone();
        assert_eq!(expression.entries[0].value, 0.7 - 0.5);
        assert_eq!(expression.entries[0].blend, Some(ExpressionBlend::Add));
        let mut invalid = expression.clone();
        invalid.source_scene_mut().unwrap().id = id();
        assert_eq!(
            {
                let mut b = document.builder();
                b.replace_expression(invalid).unwrap();
                b.freeze().unwrap_err().code
            },
            "INVALID_EXPRESSION_SOURCE_SCENE"
        );
        assert_eq!(document.expression(scene), Some(&expression));

        let invalid_duration = xml.replace(r#"xs.n="duration">8"#, r#"xs.n="duration">0"#);
        let invalid_fade = xml.replace(
            r#"<CMutableSequence xs.n="valueData">"#,
            r#"<map xs.n="optionParam"><s xs.n="KEY_ATTR_FADE_IN">inf</s></map><CMutableSequence xs.n="valueData">"#,
        );
        for (xml, code) in [
            (invalid_duration, "INVALID_MOTION_DURATION"),
            (invalid_fade, "INVALID_MOTION_FADE"),
        ] {
            let bytes = crate::caff::encode(Vec::new(), xml.as_bytes(), 0).unwrap();
            let error = read(&bytes, &base).unwrap_err();
            assert!(error.to_string().contains(code), "{error}");
        }
    }

    fn animation_with_sources(sources: &str, scene: &str) -> Vec<u8> {
        let xml = format!(
            r#"<root><main><CAnimation>
          <CResource_Linked_Model><File xs.n="srcFile" path="model.cmo3"/></CResource_Linked_Model>
          <carray_list xs.n="_scenes"><CSceneSource>
            <CSceneGuid xs.n="guid" uuid="{scene}"/><s xs.n="sceneName">Pose</s>
            <CMvMovieInfo xs.n="movieInfo"><d xs.n="fps">30</d><i xs.n="duration">8</i></CMvMovieInfo>
            <CTrackSourceSet xs.n="trackSourceSet"><carray_list xs.n="_sources">{sources}</carray_list></CTrackSourceSet>
          </CSceneSource></carray_list>
        </CAnimation></main></root>"#
        );
        crate::caff::encode(Vec::new(), xml.as_bytes(), 0).unwrap()
    }

    fn unkeyed_effect(effect: &str, guid: &str, value: f32) -> String {
        format!(
            r#"<effect xs.n="{effect}"><carray_list xs.n="attrList"><CMvAttrF>
          <guid xs.n="guid" uuid="{guid}"/>
          <CMutableSequence xs.n="valueData"><d xs.n="baseValue">{value}</d><array xs.n="points"/></CMutableSequence>
        </CMvAttrF></carray_list></effect>"#
        )
    }

    #[test]
    fn unkeyed_model_opacity_preserves_its_initial_override() {
        let scene = id();
        let source = r#"<CMvTrack_Live2DModel_Source>
          <effect xs.n="visualEffect"><carray_list xs.n="attrList"><CMvAttrF>
            <id xs.n="id" idstr="opacity"/>
            <CMutableSequence xs.n="valueData"><d xs.n="baseValue">0.25</d><array xs.n="points"/></CMutableSequence>
          </CMvAttrF></carray_list></effect>
        </CMvTrack_Live2DModel_Source>"#;
        let mut bytes = animation_with_sources(source, &scene);
        for _ in 0..2 {
            let doc = DocumentState::new(&id(), zipzi_core::ModelSetup::default().into())
                .unwrap()
                .builder();
            let doc = read(&bytes, &doc.preview().unwrap()).unwrap();
            let tracks = &doc.motion(&scene).unwrap().tracks;
            assert_eq!(tracks.len(), 1);
            assert_eq!(
                tracks[0].target,
                MotionTrackTarget::Property {
                    key: zipzi_core::function::PropertyKey::ModelOpacity
                }
            );
            assert_eq!(tracks[0].initial.value, 0.25);
            bytes = crate::encode_can3(&doc, &Default::default()).unwrap().bytes;
        }
    }

    #[test]
    fn unkeyed_part_visibility_survives_expression_engineering_roundtrip() {
        let parameter = id();
        let part = id();
        let scene = id();
        let mut base = DocumentState::new(
            &id(),
            zipzi_core::Canvas::new(100., 100., Default::default(), 1.).into(),
        )
        .unwrap()
        .builder();
        assert!(base
            .create_parameter(zipzi_core::Parameter {
                id: parameter.clone(),
                runtime_id: "P".into(),
                name: "P".into(),
                ..Default::default()
            })
            .is_ok());
        assert!(base
            .create_part(zipzi_core::Part {
                id: part.clone(),
                runtime_id: "Part".into(),
                name: "Part".into(),
                ..Default::default()
            })
            .is_ok());
        let sources = format!(
            "<CMvTrack_Live2DModel_Source>{}{}</CMvTrack_Live2DModel_Source>",
            unkeyed_effect("keyParamEffect", &parameter, 0.5),
            unkeyed_effect("partsVisibleEffect", &part, 0.)
        );
        let mut bytes = animation_with_sources(&sources, &scene);
        for _ in 0..2 {
            let doc = base.clone();
            let doc = read(&bytes, &doc.preview().unwrap()).unwrap();
            let source = doc.expression(&scene).unwrap().source_scene().unwrap();
            let setup = source
                .tracks
                .iter()
                .find(|t| {
                    t.target
                        == MotionTrackTarget::Property {
                            key: zipzi_core::function::PropertyKey::PartOpacity {
                                part: part.clone(),
                            },
                        }
                })
                .unwrap();
            assert_eq!(setup.initial.time, 0.);
            assert_eq!(setup.initial.value, 0.);
            bytes = crate::encode_can3(&doc, &Default::default()).unwrap().bytes;
        }
    }

    #[test]
    fn repeated_instances_of_one_model_are_rejected_without_changing_document() {
        let parameter = id();
        let source = format!(
            "<CMvTrack_Live2DModel_Source>{}</CMvTrack_Live2DModel_Source>",
            unkeyed_effect("keyParamEffect", &parameter, 0.5)
        );
        let bytes = animation_with_sources(&source.repeat(2), &id());
        assert_eq!(paths(&bytes).unwrap(), ["model.cmo3"]);
        let mut doc = DocumentState::new(&id(), zipzi_core::ModelSetup::default().into())
            .unwrap()
            .builder();
        assert!(doc
            .create_parameter(zipzi_core::Parameter {
                id: parameter,
                runtime_id: "P".into(),
                name: "P".into(),
                ..Default::default()
            })
            .is_ok());
        let doc = doc.freeze().unwrap().state;
        let revision = doc.content_id();
        let error = read(&bytes, &doc).unwrap_err();
        assert!(error.to_string().contains("Multiple model"), "{error}");
        assert_eq!(doc.content_id(), revision);
        assert!(doc.expression_order().is_empty());
        assert!(doc.motion_order().is_empty());
    }
}
