//! Direct reference queries. Keep the native object index lazy and overlay
//! authored calls, data dependencies and shared rigs once per content version.
use super::*;
use crate::{ObjectIndex, RelationKind};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReferenceNode {
    Object(ObjectRef),
    Definition(String),
    Rig(String),
    Character,
    Unknown(String),
}
use ReferenceNode as N;
impl From<&AssetKey> for ReferenceNode {
    fn from(key: &AssetKey) -> Self {
        match key {
            AssetKey::Motion(m) => N::Object(ObjectRef::new(K::Motion, &m.clip_id)),
            AssetKey::Expression(id) => N::Object(ObjectRef::new(K::Expression, id)),
            AssetKey::Definition(id) => N::Definition(id.clone()),
            AssetKey::Physics(id) => N::Object(ObjectRef::new(K::PhysicsGroup, id)),
            AssetKey::Pose(id) => N::Object(ObjectRef::new(K::PoseGroup, id)),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceRole {
    Object(RelationKind, String),
    Call(String),
    ConstraintInput(zipzi_core::skeleton::ConstraintChannel),
    Read,
    Write,
    Rig,
    Registration,
}
#[derive(Clone, Debug)]
pub struct ReferenceRow {
    pub node: ReferenceNode,
    pub roles: Vec<ReferenceRole>,
}
#[derive(Default)]
pub(super) struct Edges {
    outgoing: HashMap<N, Vec<ReferenceRow>>,
    incoming: HashMap<N, Vec<ReferenceRow>>,
    keys: HashMap<N, AssetKey>,
}
fn insert(rows: &mut Vec<ReferenceRow>, node: N, role: ReferenceRole) {
    if let Some(row) = rows.iter_mut().find(|r| r.node == node) {
        if !row.roles.contains(&role) {
            row.roles.push(role)
        }
    } else {
        rows.push(ReferenceRow {
            node,
            roles: vec![role],
        })
    }
}
impl Edges {
    pub(super) fn add(&mut self, a: N, b: N, role: ReferenceRole) {
        insert(
            self.outgoing.entry(a.clone()).or_default(),
            b.clone(),
            role.clone(),
        );
        insert(self.incoming.entry(b).or_default(), a, role);
    }
    pub(super) fn new(index: &AssetIndex) -> Self {
        let mut edges = Self::default();
        let mut registrations = HashMap::new();
        for row in &index.rows {
            if let AssetKey::Motion(m) = &row.key {
                *registrations.entry(&m.clip_id).or_insert(0) += 1;
            }
        }
        for row in &index.rows {
            let node = N::from(&row.key);
            edges
                .keys
                .entry(node.clone())
                .or_insert_with(|| row.key.clone());
            if let AssetKey::Motion(m) = &row.key
                && let Some(entry) = &m.entry
            {
                let registration = N::Object(ObjectRef::new(K::MotionRegistration, entry));
                edges.keys.insert(registration.clone(), row.key.clone());
                if registrations[&m.clip_id] > 1 {
                    edges.add(registration, node.clone(), ReferenceRole::Registration);
                }
            }
            if let AssetKey::Physics(id) = &row.key {
                let rig = index.rigs.get(id).unwrap_or(id);
                if index.rigs.contains_key(id) || index.rigs.values().any(|v| v == id) {
                    edges.add(node.clone(), N::Rig(rig.clone()), ReferenceRole::Rig);
                }
            }
        }
        edges
    }
    pub(super) fn add_calls(&mut self, index: &AssetIndex, graph: &Dependencies) {
        let mut seen = HashSet::new();
        for row in &index.rows {
            let Some(def) = &row.definition else { continue };
            if !seen.insert(def) {
                continue;
            }
            let node = N::from(&row.key);
            for (owner, i) in graph.incoming.get(def).into_iter().flatten() {
                let call = &graph.calls[owner][*i].0;
                for link in graph.links(owner, vec![call.clone()], vec![]) {
                    for (host, _) in link.destinations() {
                        let src = match host {
                            AssetHost::Asset(k) => N::from(k),
                            AssetHost::Constraint(id) => {
                                N::Object(ObjectRef::new(K::RigConstraint, id))
                            }
                            AssetHost::Axis(id) => N::Object(ObjectRef::new(K::Parameter, id)),
                            AssetHost::Object(o) => N::Object(o.clone()),
                            AssetHost::Character => N::Character,
                            AssetHost::Unknown => N::Unknown(link.name.clone()),
                        };
                        self.add(src, node.clone(), ReferenceRole::Call(call.clone()));
                    }
                }
            }
        }
    }
}

pub struct ReferenceIndex {
    pub assets: Arc<AssetIndex>,
    objects: Arc<ObjectIndex>,
}
impl Document {
    pub fn references(&self) -> ReferenceIndex {
        ReferenceIndex {
            assets: self.asset_index(),
            objects: self.object_index(),
        }
    }
}
impl ReferenceIndex {
    fn edges(&self) -> &Edges {
        static EMPTY: std::sync::LazyLock<Edges> = std::sync::LazyLock::new(Edges::default);
        self.assets.graph().map_or(&*EMPTY, |g| &g.edges)
    }
    pub fn outgoing(&self, node: &N) -> Vec<ReferenceRow> {
        self.adjacent(node, false)
    }
    pub fn incoming(&self, node: &N) -> Vec<ReferenceRow> {
        self.adjacent(node, true)
    }
    pub fn asset(&self, node: &N) -> Option<&AssetKey> {
        self.edges().keys.get(node)
    }
    pub fn name(&self, node: &N) -> String {
        match node {
            N::Object(o) if o.kind == K::MotionRegistration => {
                let name = self.objects.name(o);
                self.asset(node)
                    .and_then(|k| self.assets.find(k))
                    .map_or_else(
                        || name.to_string(),
                        |row| {
                            format!(
                                "{} · {} #{}",
                                name,
                                row.group.as_deref().unwrap_or_default(),
                                row.ordinal
                            )
                        },
                    )
            }
            N::Object(o) => self.objects.name(o).into(),
            N::Definition(id) => self
                .assets
                .model
                .function_catalog()
                .get(id)
                .map_or_else(|| id.clone(), |t| t.name.clone()),
            N::Rig(id) => self
                .objects
                .name(&ObjectRef::new(K::PhysicsGroup, id))
                .to_owned(),
            N::Character => CHARACTER_INSTANCE.into(),
            N::Unknown(id) => id.clone(),
        }
    }
    pub fn valid(&self, node: &N) -> bool {
        match node {
            N::Object(o) => self.objects.get(o).is_some() || self.asset(node).is_some(),
            N::Definition(_) => self.asset(node).is_some(),
            N::Rig(_) => self.edges().incoming.contains_key(node),
            _ => true,
        }
    }
    // Tracks, keys and physics controls are edited inside their owners.
    // Their containment edges would hide the actual dependencies in this view.
    fn visible(rel: &crate::Relation) -> bool {
        if rel.source.kind == K::MotionRegistration && rel.target.kind == K::Motion {
            return false;
        }
        !(rel.kind == RelationKind::Contains
            && matches!(
                rel.source.kind,
                K::Motion | K::MotionTrack | K::PhysicsGroup
            ))
    }
    pub fn has_neighbors(&self, node: &N, incoming: bool) -> bool {
        let edges = self.edges();
        let map = if incoming {
            &edges.incoming
        } else {
            &edges.outgoing
        };
        if map.contains_key(node) {
            return true;
        }
        let N::Object(o) = node else { return false };
        if incoming {
            self.objects.incoming(o).any(Self::visible)
        } else {
            self.objects.outgoing(o).any(Self::visible)
        }
    }
    fn adjacent(&self, node: &N, incoming: bool) -> Vec<ReferenceRow> {
        let edges = self.edges();
        let map = if incoming {
            &edges.incoming
        } else {
            &edges.outgoing
        };
        let mut rows = map.get(node).cloned().unwrap_or_default();
        if let N::Object(o) = node {
            if incoming {
                for rel in self.objects.incoming(o).filter(|r| Self::visible(r)) {
                    insert(
                        &mut rows,
                        N::Object(rel.source.clone()),
                        ReferenceRole::Object(rel.kind, rel.detail.clone()),
                    );
                }
            } else {
                for rel in self.objects.outgoing(o).filter(|r| Self::visible(r)) {
                    insert(
                        &mut rows,
                        N::Object(rel.target.clone()),
                        ReferenceRole::Object(rel.kind, rel.detail.clone()),
                    );
                }
            }
        }
        rows
    }
}
