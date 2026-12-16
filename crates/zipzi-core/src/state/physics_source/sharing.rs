//! A shared rig owns the configuration. Driver IDs, target rows, particle
//! addresses and enablement belong to the call. Domain edits can use either
//! call's local IDs. Convert them to the definition's coordinates before diffing.
use super::*;

type Links = BTreeMap<String, String>;

fn mismatch(id: &str) -> Status {
    Status::error(
        "SHARED_PHYSICS_LAYOUT",
        format!("physics/{id}: detach before changing input or node layout"),
    )
}

impl PhysicsSource {
    fn calls(&self) -> impl Iterator<Item = &PhysicsCall> {
        self.groups.iter().map(|g| g.source().unwrap())
    }
    fn links(&self) -> Links {
        self.calls()
            .filter_map(|g| Some((g.call.id.clone(), g.owner.clone()?)))
            .collect()
    }

    /// Start with independent, local calls. If this came from a domain edit,
    /// identify the unique change per definition. Restoring an archive never
    /// reconciles conflicting edits or guesses a missing owner.
    fn bind(mut self, links: &Links, previous: Option<&Self>) -> Result<Self, Status> {
        let mut uses = BTreeMap::<&str, Vec<&str>>::new();
        for (id, owner) in links {
            if links.contains_key(owner) {
                return Err(mismatch(id));
            }
            uses.entry(owner).or_insert_with(|| vec![owner]).push(id);
        }
        let indices: HashMap<_, _> = self
            .calls()
            .enumerate()
            .map(|(i, g)| (g.call.id.clone(), i))
            .collect();
        let prior: HashMap<_, _> = previous
            .into_iter()
            .flat_map(Self::calls)
            .map(|g| (g.call.id.as_str(), g))
            .collect();
        for (owner, sites) in uses {
            let index = |id: &str| indices.get(id).copied().ok_or_else(|| mismatch(id));
            let leader = self.groups[index(owner)?].source().unwrap();
            let key = leader.call.function_id.clone();
            let mut rig = leader.rig.clone();
            if let Some(old) = prior.get(owner) {
                let mut change = None;
                for &id in &sites {
                    let prev = prior.get(id).ok_or_else(|| mismatch(id))?;
                    let next = self.groups[index(id)?].source().unwrap();
                    if next.rig.inputs.len() != prev.rig.inputs.len()
                        || next.rig.nodes.len() != prev.rig.nodes.len()
                    {
                        return Err(mismatch(id));
                    }
                    let mut config = (*next.rig).clone();
                    for (port, origin) in config.inputs.iter_mut().zip(&prev.rig.inputs) {
                        if prev.call.arguments[&origin.id].input() != Some(port.id.as_str()) {
                            return Err(mismatch(id));
                        }
                        port.id.clone_from(&origin.id);
                    }
                    for (i, node) in config.nodes.iter_mut().enumerate() {
                        let origin = &prev.rig.nodes[i].id;
                        if &node.id != prev.node_ids.get(i).unwrap_or(origin) {
                            return Err(mismatch(id));
                        }
                        node.id.clone_from(origin);
                    }
                    if config != *old.rig {
                        if change.as_ref().is_some_and(|other| other != &config) {
                            return Err(Status::error("CONFLICTING_FUNCTION_EDIT", &key));
                        }
                        change = Some(config);
                    }
                }
                rig = change.map(Arc::new).unwrap_or_else(|| old.rig.clone());
            }
            for id in sites {
                let slot = &mut self.groups[index(id)?];
                let mut next = slot.source().unwrap().clone();
                if next.rig.inputs.len() != rig.inputs.len()
                    || next.rig.nodes.len() != rig.nodes.len()
                {
                    return Err(mismatch(id));
                }
                if id != owner {
                    next.owner = Some(owner.to_owned());
                    next.call.function_id.clone_from(&key);
                    next.call.arguments = rig
                        .inputs
                        .iter()
                        .zip(&next.rig.inputs)
                        .map(|(port, row)| (port.id.clone(), row.id.clone().into()))
                        .collect();
                    next.node_ids = next.rig.nodes.iter().map(|n| n.id.clone()).collect();
                }
                next.rig = rig.clone();
                *slot = Arc::new(FunctionRecord::Published {
                    source: Arc::new(next),
                    view: Default::default(),
                });
            }
        }
        Ok(self)
    }
}

fn record(source: PhysicsSource) -> Arc<FunctionRecord<Option<Arc<PhysicsAsset>>>> {
    Arc::new(FunctionRecord::Published {
        source: Arc::new(Some(source)),
        view: Default::default(),
    })
}

impl DocumentState {
    pub fn physics_links(&self) -> Links {
        self.content
            .physics
            .source()
            .and_then(Option::as_ref)
            .map(PhysicsSource::links)
            .unwrap_or_default()
    }

    pub fn restore_native_stages(mut self, graph: &FunctionGraph) -> Result<Self, Status> {
        self.stage_format = true;
        if let Some(binding) = self.physics_binding() {
            let root = &binding.instance_id;
            let Some(FunctionDef::Composite(body)) = graph.functions.get(root) else {
                return Err(mismatch(root));
            };
            let mut links = Links::new();
            let prefix = format!("{root}/rig/");
            for call in &body.calls {
                let owner = call
                    .function_id
                    .strip_prefix(&prefix)
                    .ok_or_else(|| mismatch(&call.id))?;
                if owner != call.id {
                    links.insert(call.id.clone(), owner.into());
                }
            }
            if !links.is_empty() {
                let source = self
                    .physics()
                    .clone()
                    .into_source(None)
                    .unwrap()
                    .bind(&links, None)?;
                Arc::make_mut(&mut self.content).physics = record(source);
            }
        }
        self = self.restore_contribution_curves(graph)?;
        if self.native_stage_graph()? != *graph {
            return Err(Status::error(
                "INVALID_FUNCTION_LAYOUT",
                "Noncanonical stage wiring or foreign records",
            ));
        }
        self.function_snapshot()?;
        Ok(self)
    }
}

impl DocumentBuilder {
    pub(in crate::state) fn set_physics_projection(
        &mut self,
        value: Option<Arc<PhysicsAsset>>,
    ) -> Result<(), Status> {
        let previous = self.content.physics.source().and_then(Option::as_ref);
        if let Some(old) = previous.filter(|s| s.calls().any(|g| g.owner.is_some())) {
            if value.as_ref().is_some_and(|a| a.id == old.binding.owner) {
                let next = record(
                    value
                        .into_source(None)
                        .unwrap()
                        .bind(&old.links(), Some(old))?,
                );
                self.content
                    .model()
                    .validate_physics_replacement_unlocked(next.as_ref().as_ref().unwrap())?;
                self.content.physics = next;
                return Ok(());
            }
        }
        self.content.physics = Arc::new(value.into());
        Ok(())
    }
}

impl DocumentBuilder {
    pub(in crate::state) fn bind_physics_call(
        &mut self,
        group: &str,
        source: Option<&str>,
    ) -> Result<(), Status> {
        let asset = self.physics().as_ref().ok_or_else(|| mismatch(group))?;
        let find = |id: &str| {
            asset
                .data
                .settings
                .iter()
                .find(|g| g.id == id)
                .ok_or_else(|| Status::error("MISSING_PHYSICS_GROUP", id))
        };
        let current = find(group)?;
        let mut links = self
            .content
            .physics
            .source()
            .and_then(Option::as_ref)
            .map(PhysicsSource::links)
            .unwrap_or_default();
        let owner = links.get(group).map(String::as_str).unwrap_or(group);
        let peers: Vec<_> = links
            .iter()
            .filter(|(id, root)| *id != group && *root == owner)
            .map(|(id, _)| id.clone())
            .collect();
        let mut affected = vec![current];
        if let Some(target) = source {
            let template = find(target)?;
            let master = links
                .get(target)
                .map(String::as_str)
                .unwrap_or(target)
                .to_owned();
            if master == owner {
                return Ok(());
            }
            if !peers.is_empty() && owner == group {
                return Err(mismatch(group));
            }
            if current.inputs.len() != template.inputs.len()
                || current.vertices.len() != template.vertices.len()
            {
                return Err(mismatch(group));
            }
            affected.push(template);
            affected.push(find(&master)?);
            links.insert(group.to_owned(), master);
        } else if owner != group {
            links.remove(group);
        } else if let Some(leader) = peers.first() {
            // When the original owner leaves, keep the remaining peers shared.
            for peer in &peers {
                affected.push(find(peer)?);
                links.insert(peer.clone(), leader.clone());
            }
            links.remove(leader);
        } else {
            return Err(Status::error("PHYSICS_ALREADY_INDEPENDENT", group));
        }
        for id in std::iter::once(asset.id.as_str())
            .chain(affected.into_iter().flat_map(|g| g.entity_ids()))
        {
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
        }
        let next = record(
            self.physics()
                .clone()
                .into_source(None)
                .unwrap()
                .bind(&links, None)?,
        );
        let model = self.content.model();
        let projected = next.as_ref().as_ref().unwrap();
        model.validate_physics_replacement_unlocked(projected)?;
        let status = model.validate_physics(projected, false);
        if !status.is_ok() {
            return Err(status);
        }
        self.roots_touched.insert(RootDomain::Physics);
        self.content.physics = next;
        Ok(())
    }
}
