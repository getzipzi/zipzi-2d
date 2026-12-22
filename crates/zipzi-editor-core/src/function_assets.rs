//! Published asset identities and their authored dependencies. A registration
//! selects playback settings. Calls and paths always address source definitions.
use crate::{Document, DocumentId, Editor, MotionSelection, ObjectKind as K, ObjectRef};
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use zipzi_core::{
    function::{Argument, CHARACTER_INSTANCE, FunctionDef},
    state::{ContentId, DocumentState},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssetKind {
    Motions,
    Expressions,
    Functions,
    Physics,
    Pose,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AssetKey {
    Motion(MotionSelection),
    Expression(String),
    Definition(String),
    Physics(String),
    Pose(String),
}
impl AssetKey {
    pub fn kind(&self) -> AssetKind {
        match self {
            Self::Motion(_) => AssetKind::Motions,
            Self::Expression(_) => AssetKind::Expressions,
            Self::Definition(_) => AssetKind::Functions,
            Self::Physics(_) => AssetKind::Physics,
            Self::Pose(_) => AssetKind::Pose,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AssetRow {
    pub key: AssetKey,
    pub name: String,
    pub group: Option<String>,
    pub ordinal: usize,
    pub definition: Option<String>,
    pub playable: bool,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetHost {
    Asset(AssetKey),
    Axis(String),
    Constraint(String),
    Object(ObjectRef),
    Character,
    Unknown,
}
#[derive(Clone, Debug)]
pub struct AssetLink {
    pub host: AssetHost,
    pub name: String,
    pub path: Vec<String>,
    pub labels: Vec<String>,
    /// Alternate registrations / input axes address the same call site.
    pub alternatives: Vec<(AssetHost, String)>,
}
#[derive(Default)]
struct Dependencies {
    roots: BTreeMap<String, String>,
    constraints: HashMap<String, String>,
    relations: HashMap<AssetKey, Vec<(ObjectRef, String, bool)>>,
    // Local call order is significant. Reverse entries point into this map.
    calls: HashMap<String, Vec<(String, String)>>,
    incoming: HashMap<String, Vec<(String, usize)>>,
    names: HashMap<String, Vec<(AssetHost, String)>>,
    axes: HashMap<String, Vec<(AssetHost, String)>>,
}
pub struct AssetIndex {
    pub content: ContentId,
    pub rows: Vec<AssetRow>,
    model: DocumentState,
    graph: std::sync::OnceLock<Option<Dependencies>>,
    pub rigs: BTreeMap<String, String>,
}
impl Document {
    pub fn asset_index(&self) -> Arc<AssetIndex> {
        let model = self.committed_model();
        let mut slot = self.asset_index.lock().unwrap();
        if let Some(old) = slot.as_ref().filter(|v| v.content == model.content_id()) {
            return old.clone();
        }
        let index = Arc::new(AssetIndex::build(&model));
        *slot = Some(index.clone());
        index
    }
}
impl AssetIndex {
    fn build(model: &DocumentState) -> Self {
        let mut rows = vec![];
        let entries = {
            model
                .motion_groups()
                .iter()
                .flat_map(|g| {
                    g.entries
                        .iter()
                        .enumerate()
                        .map(move |(i, r)| (Some(&g.name), i, r))
                })
                .chain(
                    model
                        .motion_roots()
                        .iter()
                        .enumerate()
                        .map(|(i, r)| (None, i, r)),
                )
        };
        for (group, i, r) in entries {
            let Some(source) = model.motion_source(&r.clip_id) else {
                continue;
            };
            let name = source.name.clone();
            let key = AssetKey::Motion(MotionSelection {
                clip_id: r.clip_id.clone(),
                entry: Some(r.id.clone()),
            });
            rows.push(AssetRow {
                key,
                name,
                group: group.cloned(),
                ordinal: i + 1,
                definition: Some(source.function_id.clone()),
                playable: crate::MotionResource::valid_duration(source.duration()),
                warnings: vec![],
            });
        }
        for id in model.expression_order() {
            let Some(e) = model.expression(id) else {
                continue;
            };
            let warnings = e
                .entries
                .iter()
                .filter_map(|entry| match &entry.target {
                    zipzi_core::document::ExpressionTarget::Unresolved { runtime_id } => {
                        Some(runtime_id.clone())
                    }
                    _ => None,
                })
                .collect();
            rows.push(AssetRow {
                key: AssetKey::Expression(id.clone()),
                name: e.name.clone(),
                group: None,
                ordinal: 0,
                definition: model.expression_binding(id).map(|b| b.instance_id.clone()),
                playable: false,
                warnings,
            });
        }
        for (id, t) in model.function_catalog() {
            rows.push(AssetRow {
                key: AssetKey::Definition(id.clone()),
                name: t.name.clone(),
                group: None,
                ordinal: 0,
                definition: Some(id.clone()),
                playable: false,
                warnings: vec![],
            });
        }
        if let Some(physics) = model.physics() {
            for rig in &physics.data.settings {
                let name = physics
                    .data
                    .meta
                    .dictionary
                    .iter()
                    .find(|d| d.id == rig.id)
                    .map_or(&rig.id, |d| &d.name);
                rows.push(AssetRow {
                    key: AssetKey::Physics(rig.id.clone()),
                    name: name.clone(),
                    group: None,
                    ordinal: 0,
                    definition: None,
                    playable: false,
                    warnings: vec![],
                });
            }
        }
        if let Some(pose) = model.pose() {
            for (i, g) in pose.groups.iter().enumerate() {
                rows.push(AssetRow {
                    key: AssetKey::Pose(g.id.clone()),
                    name: g.name.clone(),
                    group: None,
                    ordinal: i + 1,
                    definition: None,
                    playable: false,
                    warnings: vec![],
                });
            }
        }
        Self {
            content: model.content_id(),
            rows,
            model: model.clone(),
            graph: Default::default(),
            rigs: model.physics_links(),
        }
    }

    fn graph(&self) -> Option<&Dependencies> {
        self.graph.get_or_init(|| self.build_graph()).as_ref()
    }
    pub fn references_loaded(&self) -> bool {
        self.graph.get().is_some()
    }

    fn build_graph(&self) -> Option<Dependencies> {
        let model = &self.model;
        let mut graph = Dependencies::default();
        let mut counts = HashMap::new();
        for row in &self.rows {
            if matches!(row.key, AssetKey::Motion(_)) {
                *counts.entry(&row.name).or_insert(0) += 1;
            }
        }
        for row in &self.rows {
            let Some(def) = &row.definition else { continue };
            let name = if matches!(row.key, AssetKey::Motion(_)) && counts[&row.name] > 1 {
                format!(
                    "{} · {} #{}",
                    row.name,
                    row.group.as_deref().unwrap_or_default(),
                    row.ordinal
                )
            } else {
                row.name.clone()
            };
            graph
                .names
                .entry(def.clone())
                .or_default()
                .push((AssetHost::Asset(row.key.clone()), name));
        }
        for id in model.skeletal_constraint_order() {
            if let (Some(b), Some(c)) =
                (model.constraint_binding(id), model.skeletal_constraint(id))
            {
                graph.constraints.insert(id.clone(), b.instance_id.clone());
                graph.names.insert(
                    b.instance_id,
                    vec![(AssetHost::Constraint(id.clone()), c.name.clone())],
                );
            }
        }
        graph.names.insert(
            CHARACTER_INSTANCE.into(),
            vec![(AssetHost::Character, String::new())],
        );
        let program = model.function_snapshot().ok()?;
        let mut relate = |key: &AssetKey, object: ObjectRef, write: bool| {
            let list = graph.relations.entry(key.clone()).or_default();
            if list.iter().any(|(r, _, w)| r == &object && write == *w) {
                return;
            }
            let label = if object.kind == K::Parameter {
                model
                    .parameter(&object.id)
                    .map(|p| format!("{} · {}", p.name, p.runtime_id))
                    .unwrap_or_else(|| object.id.clone())
            } else {
                match object.kind {
                    K::Mesh => model.mesh(&object.id).map(|m| m.name.clone()),
                    K::Bone => model.bone(&object.id).map(|b| b.name.clone()),
                    K::RigConstraint => model
                        .skeletal_constraint(&object.id)
                        .map(|c| c.name.clone()),
                    K::Attachment => model
                        .attachment_path(&zipzi_core::document::AttachmentRef::Resolved {
                            attachment_id: object.id.clone(),
                        })
                        .map(str::to_string),
                    _ => None,
                }
                .unwrap_or_else(|| object.id.clone())
            };
            list.push((object, label, write));
        };
        if let Some(physics) = model.physics() {
            for group in &physics.data.settings {
                let key = AssetKey::Physics(group.id.clone());
                for input in &group.inputs {
                    if let Some(id) = input.source.parameter_id() {
                        relate(&key, ObjectRef::new(K::Parameter, id), false);
                    }
                }
                for output in &group.outputs {
                    if let Some(id) = output.destination.parameter_id() {
                        relate(&key, ObjectRef::new(K::Parameter, id), true);
                    }
                }
            }
        }
        for id in model.expression_order() {
            let key = AssetKey::Expression(id.clone());
            for call in model.expression_calls(id) {
                for arg in call.arguments.values() {
                    if let zipzi_core::function::ExpressionInput::Parameter { parameter } = arg {
                        relate(&key, ObjectRef::new(K::Parameter, parameter), false);
                    }
                }
            }
        }
        for (id, instance) in program.instances() {
            graph.roots.insert(id.clone(), instance.function_id.clone());
            let Some(hosts) = graph
                .names
                .get(id)
                .or_else(|| graph.names.get(&instance.function_id))
            else {
                continue;
            };
            for (host, _) in hosts {
                let AssetHost::Asset(key) = host else {
                    continue;
                };
                for application in &instance.applications {
                    use zipzi_core::function::Target;
                    let object = match &application.target {
                        Target::Property { key, .. } => {
                            crate::TimelineChannelId::Property(key.clone()).object()
                        }
                        Target::Expression {
                            parameter:
                                zipzi_core::document::ExpressionTarget::Resolved { parameter_id },
                            ..
                        } => Some(ObjectRef::new(K::Parameter, parameter_id)),
                        _ => None,
                    };
                    if let Some(object) = object {
                        relate(key, object, true);
                    }
                }
            }
        }
        for entry in model
            .motion_groups()
            .iter()
            .flat_map(|g| &g.entries)
            .chain(model.motion_roots())
        {
            if let Some(zipzi_core::document::AttachmentRef::Resolved { attachment_id }) =
                &entry.sound
            {
                let key = AssetKey::Motion(MotionSelection {
                    clip_id: entry.clip_id.clone(),
                    entry: Some(entry.id.clone()),
                });
                relate(&key, ObjectRef::new(K::Attachment, attachment_id), false);
            }
        }
        for (owner, def) in &program.graph().functions {
            let FunctionDef::Composite(c) = def else {
                continue;
            };
            for (i, call) in c.calls.iter().enumerate() {
                graph
                    .calls
                    .entry(owner.clone())
                    .or_default()
                    .push((call.id.clone(), call.function_id.clone()));
                graph
                    .incoming
                    .entry(call.function_id.clone())
                    .or_default()
                    .push((owner.clone(), i));
            }
            if owner == CHARACTER_INSTANCE {
                let calls: HashMap<_, _> = c.calls.iter().map(|v| (&v.id, v)).collect();
                for call in &c.calls {
                    if !graph.names.contains_key(&call.function_id) {
                        continue;
                    }
                    let mut stack = vec![call];
                    let mut seen = HashSet::new();
                    let mut inputs = HashSet::new();
                    while let Some(edge) = stack.pop() {
                        if !seen.insert(&edge.id) {
                            continue;
                        }
                        if let Some(weights) = &edge.weights {
                            for id in weights.table.iter().chain(&weights.constraints) {
                                if let Some(parent) = calls.get(id) {
                                    stack.push(*parent);
                                }
                            }
                        }
                        for arg in edge.arguments.values() {
                            match arg {
                                Argument::Input(id) => {
                                    inputs.insert(id);
                                }
                                Argument::Output { call_id, .. } => {
                                    if let Some(parent) = calls.get(call_id) {
                                        stack.push(*parent)
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    for id in model
                        .parameter_order()
                        .iter()
                        .filter(|id| inputs.contains(id))
                    {
                        for (host, _) in &graph.names[&call.function_id] {
                            if let AssetHost::Asset(key) = host {
                                relate(key, ObjectRef::new(K::Parameter, id), false);
                            }
                        }
                        if let Some(p) = model.parameter(id) {
                            graph
                                .axes
                                .entry(call.id.clone())
                                .or_default()
                                .push((AssetHost::Axis(id.clone()), p.name.clone()));
                        }
                    }
                }
            }
        }
        Some(graph)
    }

    pub fn relations(&self, key: &AssetKey) -> &[(ObjectRef, String, bool)] {
        self.graph()
            .and_then(|g| g.relations.get(key))
            .map_or(&[], Vec::as_slice)
    }
    pub fn constraint_assets(&self, id: &str) -> Vec<AssetLink> {
        let Some(def) = self.graph().and_then(|g| g.constraints.get(id)) else {
            return vec![];
        };
        self.calls(def, false)
    }
    pub fn direct_count(&self, id: &str) -> Option<usize> {
        Some(self.graph()?.incoming.get(id).map_or(0, Vec::len))
    }
    pub fn find(&self, key: &AssetKey) -> Option<&AssetRow> {
        self.rows.iter().find(|r| &r.key == key)
    }
    pub fn calls(&self, id: &str, incoming: bool) -> Vec<AssetLink> {
        let Some(g) = self.graph() else { return vec![] };
        let mut result = vec![];
        if incoming {
            for (owner, i) in g.incoming.get(id).into_iter().flatten() {
                let call = &g.calls[owner][*i].0;
                result.extend(g.links(owner, vec![call.clone()], vec![call.clone()]));
            }
        } else {
            for (call, child) in g.calls.get(id).into_iter().flatten() {
                if g.names.contains_key(child) {
                    result.extend(g.links(child, vec![call.clone()], vec![call.clone()]));
                }
            }
        }
        result
    }
    /// Keep only ancestors of this source. A shared subgraph can have far
    /// more occurrences than edges, so stop as soon as the requested page fills.
    pub fn paths(&self, id: &str, offset: usize, limit: usize) -> Vec<AssetLink> {
        let Some(g) = self.graph() else { return vec![] };
        let mut ancestors = HashSet::new();
        let mut todo = vec![id];
        while let Some(child) = todo.pop() {
            for (parent, _) in g.incoming.get(child).into_iter().flatten() {
                if ancestors.insert(parent.as_str()) {
                    todo.push(parent);
                }
            }
        }
        let mut rows = vec![];
        let mut skip = offset;
        for (instance, root) in &g.roots {
            if !ancestors.contains(root.as_str()) {
                continue;
            }
            let mut stack = vec![(root, 0usize)];
            let mut path = vec![];
            let mut labels = vec![];
            while let Some((node, index)) = stack.last_mut() {
                let Some((call, child)) = g.calls.get(*node).and_then(|v| v.get(*index)) else {
                    stack.pop();
                    path.pop();
                    labels.pop();
                    continue;
                };
                *index += 1;
                if child != id && !ancestors.contains(child.as_str()) {
                    continue;
                }
                path.push(call.clone());
                labels.push(
                    g.names
                        .get(child)
                        .and_then(|v| v.first())
                        .map_or_else(|| call.clone(), |x| x.1.clone()),
                );
                if child == id {
                    let host = if g.names.contains_key(instance) {
                        instance
                    } else {
                        root
                    };
                    for link in g.links(host, path.clone(), labels.clone()) {
                        if skip > 0 {
                            skip -= 1;
                            continue;
                        }
                        if rows.len() == limit {
                            return rows;
                        }
                        rows.push(link);
                    }
                    path.pop();
                    labels.pop();
                } else {
                    stack.push((child, 0));
                }
            }
        }
        rows
    }
    pub fn used_by(&self, needle: &str) -> HashSet<String> {
        let mut hit = HashSet::new();
        let Some(g) = self.graph() else { return hit };
        let matches = |s: &str| s.to_lowercase().contains(needle);
        let mut todo = vec![];
        for row in &self.rows {
            if let Some(id) = &row.definition
                && self
                    .relations(&row.key)
                    .iter()
                    .any(|(o, label, _)| matches(&o.id) || matches(label))
            {
                todo.push(id);
            }
        }
        for (id, hosts) in &g.names {
            if matches(id) || hosts.iter().any(|(_, n)| matches(n)) {
                todo.push(id);
            }
        }
        for (owner, calls) in &g.calls {
            for (call, child) in calls {
                if matches(call)
                    || (owner == CHARACTER_INSTANCE
                        && g.axes
                            .get(call)
                            .is_some_and(|axes| axes.iter().any(|(_, n)| matches(n))))
                {
                    todo.push(child)
                }
            }
        }
        while let Some(id) = todo.pop() {
            if hit.insert(id.clone()) {
                todo.extend(
                    g.calls
                        .get(id)
                        .into_iter()
                        .flatten()
                        .map(|(_, child)| child),
                );
            }
        }
        hit
    }
}
impl AssetLink {
    pub fn destinations(&self) -> impl Iterator<Item = (&AssetHost, &str)> {
        std::iter::once((&self.host, self.name.as_str())).chain(
            self.alternatives
                .iter()
                .map(|(host, name)| (host, name.as_str())),
        )
    }
}
impl Dependencies {
    fn links(&self, host: &str, path: Vec<String>, labels: Vec<String>) -> Vec<AssetLink> {
        let axes = if host == CHARACTER_INSTANCE {
            path.first().and_then(|k| self.axes.get(k))
        } else {
            None
        };
        let Some(names) = axes.or_else(|| self.names.get(host)) else {
            return vec![AssetLink {
                host: AssetHost::Unknown,
                name: host.into(),
                path,
                labels,
                alternatives: vec![],
            }];
        };
        let Some(((key, name), alternatives)) = names.split_first() else {
            return vec![];
        };
        vec![AssetLink {
            host: key.clone(),
            name: name.clone(),
            path,
            labels,
            alternatives: alternatives.to_vec(),
        }]
    }
}

impl Editor {
    pub fn inspect_asset(&mut self, document: DocumentId, key: &AssetKey) -> Result<()> {
        if let AssetKey::Motion(m) = key
            && self.motion_caller().is_none()
            && self.edit_target() == crate::EditTarget::Motion
            && self.active_asset().as_ref() == Some(key)
            && self
                .animation()
                .is_some_and(|a| a.motion.as_ref() == Some(m))
        {
            return self
                .inspect_animation_resource(document, ObjectRef::new(K::Motion, &m.clip_id));
        }
        self.open_asset(document, key)
    }
    pub fn open_asset(&mut self, document: DocumentId, key: &AssetKey) -> Result<()> {
        ensure!(self.active_id() == Some(document), "Document changed");
        match key {
            AssetKey::Motion(m) => self.select_motion(document, m.clone()),
            AssetKey::Expression(id) => self.open_expression(document, id),
            AssetKey::Definition(id) => self.open_function_definition(document, id),
            AssetKey::Physics(id) => {
                self.inspect_authoring_object(document, ObjectRef::new(K::PhysicsGroup, id))
            }
            AssetKey::Pose(id) => {
                self.inspect_authoring_object(document, ObjectRef::new(K::PoseGroup, id))
            }
        }
    }
    pub fn follow_asset(&mut self, document: DocumentId, host: &AssetHost) -> Result<()> {
        ensure!(self.active_id() == Some(document), "Document changed");
        self.follow_asset_at(document, host, None)
    }
    pub fn follow_asset_at(
        &mut self,
        document: DocumentId,
        host: &AssetHost,
        call: Option<&str>,
    ) -> Result<()> {
        ensure!(self.active_id() == Some(document), "Document changed");
        self.follow_source(|e| match host {
            AssetHost::Asset(key) => {
                e.open_asset(document, key)?;
                if let Some(call) = call {
                    e.focus_asset_call(key, call);
                }
                Ok(())
            }
            AssetHost::Object(obj) => e.inspect_authoring_object(document, obj.clone()),
            AssetHost::Constraint(id) => {
                e.inspect_authoring_object(document, ObjectRef::new(K::RigConstraint, id))
            }
            AssetHost::Axis(id) => e.open_character_axis(document, id),
            _ => anyhow::bail!("No editable owner"),
        })
    }
}

/// Catalog edits operate on named definitions, never on generated stage bodies.
#[derive(Clone, Debug)]
pub enum DefinitionEdit {
    Create,
    Rename(String),
    Duplicate(String),
    Delete(String),
}
