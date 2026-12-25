/// Persistent record collections; writes never use string field patches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum RecordDomain {
    Asset,
    Parameter,
    Part,
    Transform,
    Mesh,
    Binding,
    SceneBinding,
    BlendKeyTable,
    BlendConstraint,
    BlendBinding,
    Glue,
    Offscreen,
    Expression,
    Motion,
    Bone,
    Slot,
    Skin,
    SkeletalConstraint,
    DrawingGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum RecordChange {
    Created,
    Replaced,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RecordWrite {
    pub domain: RecordDomain,
    pub id: String,
    pub change: RecordChange,
}

/// Net writes, derived solely from typed writes and their touched records.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WriteSet {
    pub(super) orders: std::collections::BTreeSet<RecordDomain>,
    pub(super) roots: std::collections::BTreeSet<RootDomain>,
    pub(super) estimated_bytes: usize,
    pub(super) records: Vec<RecordWrite>,
    pub(super) setup: bool,
    pub(super) assets_order: bool,
    pub(super) parameters_order: bool,
    #[serde(skip)]
    pub(super) animation_inputs_changed: bool,
}

impl WriteSet {
    pub(super) fn timeline_inputs_changed(&self) -> bool {
        let used_record = |domain| {
            !matches!(
                domain,
                RecordDomain::Asset | RecordDomain::Motion | RecordDomain::Expression
            )
        };
        self.setup_changed()
            || self
                .records()
                .iter()
                .any(|record| used_record(record.domain))
            || self.changed_orders().any(used_record)
            || self.root_changed(RootDomain::EditorState)
            || self.changed_content_roots().any(|root| {
                !matches!(
                    root,
                    RootDomain::MotionGroups
                        | RootDomain::MotionRoots
                        | RootDomain::PackageAttachments
                        | RootDomain::MissingAttachments
                )
            })
    }

    /// The same touched domains in the opposite publication direction.
    /// The history estimate belongs to the retained step, so it is unchanged.
    pub fn reversed(&self) -> Self {
        let mut reversed = self.clone();
        for record in &mut reversed.records {
            if matches!(
                record.domain,
                RecordDomain::Motion | RecordDomain::Expression
            ) && record.change == RecordChange::Created
            {
                reversed.animation_inputs_changed = true;
            }
            record.change = match record.change {
                RecordChange::Created => RecordChange::Deleted,
                RecordChange::Deleted => RecordChange::Created,
                RecordChange::Replaced => RecordChange::Replaced,
            };
        }
        reversed
    }
    /// Fixed conservative step estimate; never an admission limit.
    pub fn estimated_bytes(&self) -> usize {
        self.estimated_bytes
    }
    pub fn root_changed(&self, domain: RootDomain) -> bool {
        self.roots.contains(&domain)
    }
    /// Every changed singleton other than editor-only preferences.
    pub fn changed_content_roots(&self) -> impl Iterator<Item = RootDomain> + '_ {
        self.roots
            .iter()
            .copied()
            .filter(|root| *root != RootDomain::EditorState)
    }

    /// Every changed record order, including assets and parameters.
    pub fn changed_orders(&self) -> impl Iterator<Item = RecordDomain> + '_ {
        self.assets_order
            .then_some(RecordDomain::Asset)
            .into_iter()
            .chain(self.parameters_order.then_some(RecordDomain::Parameter))
            .chain(self.orders.iter().copied())
    }

    pub fn only_editor_state_changed(&self) -> bool {
        self.root_changed(RootDomain::EditorState)
            && !self.animation_inputs_changed
            && self.records.is_empty()
            && !self.setup
            && self.changed_orders().next().is_none()
            && self.changed_content_roots().next().is_none()
    }
    pub fn records(&self) -> &[RecordWrite] {
        &self.records
    }
    /// Existing playback recipes must be rebuilt when their evaluated inputs change.
    pub fn animation_inputs_changed(&self) -> bool {
        self.animation_inputs_changed
    }
    pub fn setup_changed(&self) -> bool {
        self.setup
    }
    pub fn order_changed(&self, domain: RecordDomain) -> bool {
        match domain {
            RecordDomain::Asset => self.assets_order,
            RecordDomain::Parameter => self.parameters_order,
            _ => self.orders.contains(&domain),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
            && !self.setup
            && !self.assets_order
            && !self.parameters_order
            && self.orders.is_empty()
            && self.roots.is_empty()
    }
}

/// Independently shared persistent singleton/metadata roots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum RootDomain {
    Functions,
    SkinSettings,
    /// The authored drawing hierarchy was enabled or disabled.
    DrawOrderGroups,
    DisplayInfo,
    HierarchyOrder,
    EditorState,
    MotionGroups,
    MotionRoots,
    Pose,
    Physics,
    MissingAttachments,
    Model3Settings,
    PackageAttachments,
}

/// Editor-only changes by affected object and presentation concern.
#[derive(Debug, Default)]
pub struct EditorStateDiff<'a> {
    pub locks: Vec<&'a str>,
    pub visibility: Vec<&'a str>,
    pub colors: Vec<&'a str>,
    pub preferences: bool,
}

impl<'a> EditorStateDiff<'a> {
    pub fn between(
        before: &'a crate::document::EditorState,
        after: &'a crate::document::EditorState,
    ) -> Self {
        use crate::document::{EditorState, ObjectEditorState};
        let EditorState {
            objects,
            rotation_bone_lengths,
            rotation_bone_reference_scales,
            rotation_bone_angle_offsets,
            cursor_preview_bindings,
            breath_preview_parameters,
            breath_preset,
            blink_timing,
        } = before;
        let mut diff = Self {
            preferences: *rotation_bone_lengths != after.rotation_bone_lengths
                || *rotation_bone_reference_scales != after.rotation_bone_reference_scales
                || *rotation_bone_angle_offsets != after.rotation_bone_angle_offsets
                || *cursor_preview_bindings != after.cursor_preview_bindings
                || *breath_preview_parameters != after.breath_preview_parameters
                || *breath_preset != after.breath_preset
                || *blink_timing != after.blink_timing,
            ..Self::default()
        };
        for id in objects
            .keys()
            .chain(after.objects.keys().filter(|id| !objects.contains_key(*id)))
        {
            let ObjectEditorState {
                locked,
                hidden_in_editor,
                display_color,
            } = before.get(id);
            let updated = after.get(id);
            if locked != updated.locked {
                diff.locks.push(id);
            }
            if hidden_in_editor != updated.hidden_in_editor {
                diff.visibility.push(id);
            }
            if display_color != updated.display_color {
                diff.colors.push(id);
            }
        }
        diff
    }

    pub fn only_locks(&self) -> bool {
        !self.locks.is_empty()
            && self.visibility.is_empty()
            && self.colors.is_empty()
            && !self.preferences
    }
}
