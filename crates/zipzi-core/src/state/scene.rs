use super::*;
#[derive(Debug, Clone)]
pub struct SceneOutcome {
    pub affected: Vec<String>,
    pub copied_ids: BTreeMap<String, String>,
    pub effects: OrganizationEffects,
    pub conversion: Option<ConversionOutcome>,
    pub work: Option<ConversionWork>,
}
impl DocumentState {
    pub fn validate_scene_edit(&self, intent: &SceneEdit) -> Result<(), Status> {
        self.content
            .model()
            .plan_scene_edit_with_control(intent.clone(), Default::default(), &Default::default())
            .map(|_| ())
    }
    pub fn drawing_group_range(&self, owner: &str) -> Result<[i32; 2], Status> {
        let model = self.content.model();
        let groups = model
            .draw_order_groups()
            .map(|groups| groups.to_vec())
            .unwrap_or_else(|| crate::draw_order::resolved_groups(&model));
        groups
            .iter()
            .find(|group| group.owner == owner)
            .map(|group| [group.min_order, group.max_order])
            .ok_or_else(|| Status::error("MISSING_DRAWING_GROUP", owner))
    }
    pub fn scene_collection(&self, collection: &SceneCollection) -> Result<Vec<String>, Status> {
        self.content.model().scene_collection(collection)
    }
    pub fn scene_field(&self, id: &str, field: SceneField) -> Result<SceneFieldValue, Status> {
        self.content.model().scene_field(id, field)
    }
    pub fn reparent_support(&self, edit: &ReparentEdit) -> Result<ReparentSupport, Status> {
        self.content.model().reparent_support(edit)
    }
}
impl DocumentBuilder {
    pub fn edit_scene(
        &mut self,
        edit: SceneEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SceneOutcome, Status> {
        let mut outcome = None;
        self.write(|this| {
            let changes = this
                .content
                .model()
                .plan_scene_edit_with_control(edit, limits, control)?;
            outcome = Some(SceneOutcome {
                affected: changes.domain.affected.clone(),
                copied_ids: changes.domain.copied.clone(),
                effects: changes.domain.effects.clone(),
                work: changes
                    .cost
                    .or_else(|| changes.reparent.as_ref().map(|p| p.cost())),
                conversion: changes.reparent.as_ref().map(|p| ConversionOutcome {
                    report: p.report().clone(),
                    work: p.cost(),
                }),
            });
            this.install_scene_delta(changes.domain.delta)?;
            if let Some(reparent) = changes.reparent {
                this.install_scene_delta(reparent.delta())?;
            }
            for (id, value, clear) in changes.patches {
                let delta = this.content.model().scene_field_delta(&id, &value, clear);
                this.install_scene_delta(delta)?;
            }
            control.check()
        })?;
        Ok(outcome.unwrap())
    }
}

impl DocumentBuilder {
    pub fn group_deformer(
        &mut self,
        create: SceneEdit,
        sources: Vec<String>,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SceneOutcome, Status> {
        let mut outcome = None;
        self.write(|this| {
            let changes = this
                .content
                .model()
                .plan_deformer_group(create, sources, limits, control)?;
            let evaluate = |candidate: &Self| {
                control.checkpoint()?;
                let mut frame = crate::DrawableFrame::default();
                let status = crate::evaluation::evaluate_frame_including_hidden(
                    &candidate.content.model(),
                    &Default::default(),
                    &mut frame,
                );
                if status.is_ok() {
                    Ok(frame)
                } else {
                    Err(status)
                }
            };
            let before = evaluate(this)?;
            this.install_scene_delta(changes.domain.delta)?;
            let after = evaluate(this)?;
            let after: HashMap<_, _> = after
                .drawables
                .iter()
                .map(|drawable| (drawable.id.as_str(), &drawable.positions))
                .collect();
            if before.drawables.len() != after.len() {
                return Err(Status::error(
                    "REPARENT_TOLERANCE_EXCEEDED",
                    "Drawable set changed",
                ));
            }
            for drawable in &before.drawables {
                control.checkpoint()?;
                let preserved = after.get(drawable.id.as_str()).is_some_and(|positions| {
                    drawable.positions.len() == positions.len()
                        && drawable.positions.iter().zip(*positions).all(|(a, b)| {
                            let error = (f64::from(a.x) - f64::from(b.x))
                                .hypot(f64::from(a.y) - f64::from(b.y));
                            let scale = f64::from(a.x).hypot(f64::from(a.y)).max(1.);
                            error.is_finite() && error <= 0.01 + 1e-6 * scale
                        })
                });
                if !preserved {
                    return Err(Status::error("REPARENT_TOLERANCE_EXCEEDED", &drawable.id));
                }
            }
            control.check()?;
            outcome = Some(SceneOutcome {
                affected: changes.domain.affected.clone(),
                copied_ids: changes.domain.copied.clone(),
                effects: changes.domain.effects.clone(),
                conversion: None,
                work: changes.cost,
            });
            Ok(())
        })?;
        Ok(outcome.unwrap())
    }
}
