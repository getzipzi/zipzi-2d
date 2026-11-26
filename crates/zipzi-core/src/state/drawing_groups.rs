use super::*;

impl Content {
    pub(super) fn draw_order_groups(&self) -> &Option<Vec<DrawOrderGroup>> {
        self.drawing_projection.get_or_init(|| {
            self.drawing_enabled
                .then(|| self.drawing_groups.ordered().cloned().collect())
        })
    }

    pub(super) fn invalidate_drawing_projection(&mut self) {
        if let Some(cache) = Arc::get_mut(&mut self.drawing_projection) {
            cache.take();
        } else {
            self.drawing_projection = Arc::default();
        }
    }
}

impl DocumentState {
    pub fn drawing_group(&self, owner: &str) -> Option<&DrawOrderGroup> {
        self.content.drawing_groups.get(owner)
    }
}

impl DocumentBuilder {
    /// Install a computed drawing hierarchy as a diff of owner-keyed records.
    /// The optional root records whether authored drawing groups are enabled.
    pub fn set_draw_order_groups(
        &mut self,
        value: Option<Vec<DrawOrderGroup>>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let enabled = value.is_some();
            let records = value
                .unwrap_or_default()
                .into_iter()
                .map(|group| (group.owner.clone(), group))
                .collect();
            let touched = this.touched.entry(RecordDomain::DrawingGroup).or_default();
            this.content.drawing_groups.replace_all(records, touched)?;
            if this.content.drawing_enabled != enabled {
                this.content.drawing_enabled = enabled;
                this.roots_touched.insert(RootDomain::DrawOrderGroups);
            }
            this.content.invalidate_drawing_projection();
            Ok(())
        })
    }
}
