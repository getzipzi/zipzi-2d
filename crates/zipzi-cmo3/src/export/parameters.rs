use super::*;
use std::collections::HashSet;
use zipzi_core::document::{CdiParameterEntry, CdiParameterRef};

pub(super) struct ParameterPalette<'a> {
    entries: Vec<&'a str>,
    parents: HashMap<&'a str, &'a str>,
    linked: HashSet<&'a str>,
    pub(super) has_unrepresentable_links: bool,
}

impl<'a> ParameterPalette<'a> {
    pub(super) fn new(doc: &'a DocumentState) -> Self {
        let display = doc.display_info();
        let mut entries = Vec::new();
        let mut parents = HashMap::new();
        for entry in display.parameters.iter().flatten() {
            if let CdiParameterEntry::Resolved {
                parameter_id,
                group_id,
                ..
            } = entry
            {
                entries.push(parameter_id.as_str());
                parents.insert(
                    parameter_id.as_str(),
                    group_id.as_deref().unwrap_or(ROOT_PARAMETER_GROUP),
                );
            }
        }
        for id in doc.parameter_order() {
            if !parents.contains_key(id.as_str()) {
                entries.push(id.as_str());
                parents.insert(id.as_str(), ROOT_PARAMETER_GROUP);
            }
        }

        let mut last_child = HashMap::new();
        let mut next_sibling = HashMap::new();
        for &id in &entries {
            if let Some(previous) = last_child.insert(parents[id], id) {
                next_sibling.insert(previous, id);
            }
        }
        let mut occupied = HashSet::new();
        let mut linked = HashSet::new();
        let mut has_unrepresentable_links = false;
        for set in display.combined_parameters.iter().flatten() {
            let pair = match set.members.as_slice() {
                [first, second] => match (&first.target, &second.target) {
                    (
                        CdiParameterRef::Resolved {
                            parameter_id: first,
                        },
                        CdiParameterRef::Resolved {
                            parameter_id: second,
                        },
                    ) => Some((first.as_str(), second.as_str())),
                    _ => None,
                },
                _ => None,
            };
            // Cubism's per-parameter flag links to the immediately following row
            // in the same palette group.
            if let Some((first, second)) = pair.filter(|(first, second)| {
                next_sibling.get(first) == Some(second)
                    && !occupied.contains(first)
                    && !occupied.contains(second)
            }) {
                occupied.extend([first, second]);
                linked.insert(first);
            } else {
                has_unrepresentable_links = true;
            }
        }
        Self {
            entries,
            parents,
            linked,
            has_unrepresentable_links,
        }
    }
}

impl Exporter<'_> {
    pub(super) fn model_viewer_settings(&self) -> N {
        use zipzi_core::document::CursorPreviewAxis as Axis;
        let mut entries = Vec::new();
        if let Some(bindings) = &self.doc.editor_state().cursor_preview_bindings {
            // Cubism fills missing parameter entries from its standard mappings.
            // Write NONE explicitly for parameters omitted from a custom mapping.
            for id in self.doc.parameter_order() {
                let (axis, weight) = bindings.get(id).map_or(("NONE", 1.), |binding| {
                    let axis = match binding.axis {
                        Axis::X => "X",
                        Axis::Y => "Y",
                        Axis::RightX => "X_R",
                        Axis::RightY => "Y_R",
                        Axis::Disabled => "NONE",
                    };
                    let weight =
                        crate::cursor_preview::weight(binding.influence_percent, binding.reversed);
                    (axis, weight)
                });
                entries.push(
                    N::new("TrackCursorSetting")
                        .field("guid", guid("CParameterGuid", id))
                        .field("value", N::enumeration("TrackCursorSettingItemType", axis))
                        .field("weight", f(weight)),
                );
            }
        }
        N::new("ModelViewerSetting").field("trackCursorSettings", N::list("array_list", entries))
    }

    pub(super) fn parameters(&mut self) -> (N, N, N) {
        let display = self.doc.display_info();
        let groups = display.parameter_groups.as_deref().unwrap_or(&[]);
        let palette = ParameterPalette::new(self.doc);
        let mut sources = Vec::new();
        let mut child_guids: HashMap<String, Vec<N>> = HashMap::new();
        for id in &palette.entries {
            child_guids
                .entry(palette.parents[id].into())
                .or_default()
                .push(guid("CParameterGuid", id));
        }
        for id in self.doc.parameter_order() {
            let p = self.doc.parameter(id).unwrap();
            let parent = palette.parents[id.as_str()];
            sources.push(
                N::new("CParameterSource")
                    .field("decimalPlaces", i(p.decimal_places))
                    .field("guid", guid("CParameterGuid", id))
                    .field("snapEpsilon", f(0.001))
                    .field("minValue", f(p.minimum))
                    .field("maxValue", f(p.maximum))
                    .field("defaultValue", f(p.default_value))
                    .field("isRepeat", b(p.repeat))
                    .field("id", ident("CParameterId", &p.runtime_id))
                    .field(
                        "paramType",
                        N::enumeration(
                            "Type",
                            if p.kind == ParameterKind::BlendShape {
                                "MORPH_TARGET"
                            } else {
                                "NORMAL"
                            },
                        ),
                    )
                    .field("name", s(&p.name))
                    .field("description", s(""))
                    .field("combined", b(palette.linked.contains(id.as_str())))
                    .field("parentGroupGuid", guid("CParameterGroupGuid", parent)),
            );
        }
        for group in groups {
            child_guids
                .entry(
                    group
                        .parent_id
                        .as_deref()
                        .unwrap_or(ROOT_PARAMETER_GROUP)
                        .into(),
                )
                .or_default()
                .push(guid("CParameterGroupGuid", &group.id));
        }
        let mut make_group = |id: &str, runtime_id: &str, name: &str, parent: Option<&str>| {
            N::new("CParameterGroup")
                .field("name", s(name))
                .field("description", s(""))
                .field("folderIsOpened", b(false))
                .field("guid", guid("CParameterGroupGuid", id))
                .field(
                    "parentGroupGuid",
                    parent.map_or(N::null(), |id| guid("CParameterGroupGuid", id)),
                )
                .field(
                    "_childGuids",
                    N::list("carray_list", child_guids.remove(id).unwrap_or_default()),
                )
                .field("id", ident("CParameterGroupId", runtime_id))
                .field("labelColor", label())
        };
        let root = self.graph.add(make_group(
            ROOT_PARAMETER_GROUP,
            "ParamGroupRoot",
            "Root Parameter Group",
            None,
        ));
        let mut group_nodes = vec![root.clone()];
        for group in groups {
            group_nodes.push(self.graph.add(make_group(
                &group.id,
                &group.runtime_id,
                &group.name,
                Some(group.parent_id.as_deref().unwrap_or(ROOT_PARAMETER_GROUP)),
            )));
        }
        (
            N::new("CParameterSourceSet").field("_sources", N::list("carray_list", sources)),
            N::new("CParameterGroupSet").field("_groups", N::list("carray_list", group_nodes)),
            root,
        )
    }
}
