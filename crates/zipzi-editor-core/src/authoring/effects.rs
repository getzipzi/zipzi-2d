//! Merge projection effects from the writes observed in publication receipts.
use std::collections::BTreeMap;

use zipzi_core::state::{DocumentState, EditorStateDiff, RecordChange, RecordDomain, RootDomain};
use zipzi_sdk::{Publication, PublicationKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentChange {
    Structure,
    Names,
    Locks,
    Visibility,
    DisplayColor,
    Appearance,
    Pose,
    MotionChannels,
    Full,
}

/// Projection changes from one or more publications. Object IDs are retained
/// for targeted updates of locks, visibility and rendered records.
#[derive(Debug, Default)]
pub struct DocumentEffect {
    changes: u16,
    objects: BTreeMap<String, u16>,
}

impl DocumentEffect {
    pub fn is_empty(&self) -> bool {
        self.changes == 0
    }

    pub fn contains(&self, change: DocumentChange) -> bool {
        self.changes & (1 << change as u16) != 0
    }

    pub fn only(&self, change: DocumentChange) -> bool {
        self.changes == (1 << change as u16)
    }

    pub fn objects_changed(&self, change: DocumentChange) -> impl Iterator<Item = &str> {
        self.objects.iter().filter_map(move |(id, changes)| {
            (changes & (1 << change as u16) != 0).then_some(id.as_str())
        })
    }

    pub(in crate::document) fn full() -> Self {
        let mut effect = Self::default();
        effect.insert(DocumentChange::Full, None);
        effect
    }

    fn insert(&mut self, change: DocumentChange, id: Option<&str>) {
        let bit = 1 << change as u16;
        self.changes |= bit;
        if let Some(id) = id {
            if let Some(existing) = self.objects.get_mut(id) {
                *existing |= bit;
            } else {
                self.objects.insert(id.to_owned(), bit);
            }
        }
    }

    pub(in crate::document) fn merge(&mut self, incoming: Self) {
        self.changes |= incoming.changes;
        if self.contains(DocumentChange::Full) {
            self.objects.clear();
        } else {
            for (id, changes) in incoming.objects {
                *self.objects.entry(id).or_default() |= changes;
            }
        }
    }

    pub(super) fn from_publication(
        receipt: &Publication,
        before: Option<&DocumentState>,
        after: &DocumentState,
    ) -> Self {
        use DocumentChange as Change;
        use RecordDomain as Record;
        use RootDomain as Root;

        if receipt.kind == PublicationKind::Unchanged {
            return Self::default();
        }
        let Some(before) = before.filter(|_| {
            receipt.kind != PublicationKind::Replace && receipt.content == after.content_id()
        }) else {
            return Self::full();
        };

        let mut effect = Self::default();
        let writes = &receipt.writes;
        if writes.setup_changed() {
            effect.insert(Change::Full, None);
        }
        if writes.changed_orders().next().is_some()
            || before.evaluation_layout_id() != after.evaluation_layout_id()
        {
            effect.insert(Change::Structure, None);
        }
        if writes.animation_inputs_changed() {
            effect.insert(Change::Pose, None);
        }
        for write in writes.records() {
            let id = Some(write.id.as_str());
            if write.change != RecordChange::Replaced {
                effect.insert(Change::Structure, id);
            }
            match write.domain {
                Record::Mesh => {
                    if let Some((old, new)) = before.mesh(&write.id).zip(after.mesh(&write.id)) {
                        if old.name != new.name {
                            effect.insert(Change::Names, id);
                        }
                        if old.appearance != new.appearance || old.draw_order != new.draw_order {
                            effect.insert(Change::Appearance, id);
                        }
                    }
                    // Other geometry and resource changes also affect the posed drawing.
                    effect.insert(Change::Pose, id);
                }
                Record::Motion | Record::Expression => effect.insert(Change::MotionChannels, id),
                Record::Asset | Record::Offscreen => {
                    let renamed = match write.domain {
                        Record::Asset => before
                            .asset(&write.id)
                            .zip(after.asset(&write.id))
                            .is_some_and(|(old, new)| old.name != new.name),
                        _ => before
                            .offscreen(&write.id)
                            .zip(after.offscreen(&write.id))
                            .is_some_and(|(old, new)| old.name != new.name),
                    };
                    if renamed {
                        effect.insert(Change::Names, id);
                    }
                    effect.insert(Change::Appearance, id);
                }
                Record::DrawingGroup => effect.insert(Change::Appearance, id),
                Record::Part
                | Record::Transform
                | Record::Bone
                | Record::Slot
                | Record::Skin
                | Record::SkeletalConstraint
                | Record::Parameter
                | Record::Binding
                | Record::SceneBinding
                | Record::BlendKeyTable
                | Record::BlendConstraint
                | Record::BlendBinding
                | Record::Glue => effect.insert(Change::Structure, id),
            }
        }
        for root in writes.changed_content_roots() {
            match root {
                Root::SkinSettings
                | Root::DrawOrderGroups
                | Root::HierarchyOrder
                | Root::DisplayInfo
                | Root::MissingAttachments
                | Root::Model3Settings
                | Root::PackageAttachments => effect.insert(Change::Structure, None),
                Root::Functions | Root::MotionGroups | Root::MotionRoots | Root::Pose | Root::Physics => {
                    effect.insert(Change::MotionChannels, None);
                }
                Root::EditorState => unreachable!("editor state is classified from its typed diff"),
            }
        }
        if writes.root_changed(Root::EditorState) {
            let diff = EditorStateDiff::between(before.editor_state(), after.editor_state());
            for id in diff.locks {
                effect.insert(Change::Locks, Some(id));
            }
            for id in diff.visibility {
                effect.insert(Change::Visibility, Some(id));
            }
            for id in diff.colors {
                effect.insert(Change::DisplayColor, Some(id));
            }
            if diff.preferences {
                effect.insert(Change::Full, None);
            }
        }
        effect
    }
}
