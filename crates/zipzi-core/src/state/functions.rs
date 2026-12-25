//! Transition between domain-shaped authoring inputs and immutable Function sources.
//! Only changed records pass through this boundary. A builder can contain raw
//! import coordinates until normalization has assigned the stable sample IDs.
use super::*;
use std::sync::OnceLock;

pub(crate) trait FunctionPayload: Clone + PartialEq {
    type Source: std::fmt::Debug + PartialEq;
    type Layout;
    /// Retain normalized shared arrays when rebuilding a projection would
    /// detach otherwise unchanged children from their previous publication.
    const KEEP_SHARED_VIEW: bool = false;
    fn into_source(self, layout: Self::Layout) -> Self::Source;
    fn project(source: &Self::Source) -> Self;
}

/// Draft writes replace one record. They never mutate a frozen projection.
#[derive(Debug)]
pub(crate) enum FunctionRecord<T: FunctionPayload> {
    Domain(Arc<T>),
    Published {
        source: Arc<T::Source>,
        view: OnceLock<Arc<T>>,
    },
}

impl<T: FunctionPayload> Clone for FunctionRecord<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Domain(value) => Self::Domain(value.clone()),
            Self::Published { source, view } => Self::Published {
                source: source.clone(),
                view: view.clone(),
            },
        }
    }
}

impl<T: FunctionPayload> From<T> for FunctionRecord<T> {
    fn from(value: T) -> Self {
        Self::Domain(Arc::new(value))
    }
}

impl<T: FunctionPayload> FunctionRecord<T> {
    pub(super) fn publish(value: Arc<T>, layout: T::Layout) -> Self {
        let source = Arc::unwrap_or_clone(value).into_source(layout);
        Self::Published {
            source: Arc::new(source),
            view: OnceLock::new(),
        }
    }

    pub(crate) fn view(&self) -> &Arc<T> {
        match self {
            Self::Domain(value) => value,
            Self::Published { source, view } => view.get_or_init(|| Arc::new(T::project(source))),
        }
    }

    pub(super) fn source(&self) -> Option<&T::Source> {
        self.source_handle().map(Arc::as_ref)
    }

    pub(super) fn source_handle(&self) -> Option<&Arc<T::Source>> {
        match self {
            Self::Domain(_) => None,
            Self::Published { source, .. } => Some(source),
        }
    }

    pub(super) fn edit(&mut self) -> &mut T {
        if let Self::Published { source, view } = self {
            *self = match view.get() {
                Some(value) if T::KEEP_SHARED_VIEW => Self::Domain(value.clone()),
                _ => Self::from(T::project(source)),
            };
        }
        let Self::Domain(value) = self else {
            unreachable!()
        };
        Arc::make_mut(value)
    }
}

impl<T: FunctionPayload> std::ops::Deref for FunctionRecord<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        self.view()
    }
}

impl<T: FunctionPayload> PartialEq for FunctionRecord<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self.source(), other.source()) {
            (Some(a), Some(b)) => a == b,
            _ => self.view() == other.view(),
        }
    }
}

impl<T: FunctionPayload, Cache: Default> Records<FunctionRecord<T>, Cache> {
    pub(super) fn source_at(&self, id: &str) -> Option<Arc<T::Source>> {
        self.get(id)
            .and_then(FunctionRecord::source_handle)
            .cloned()
    }

    /// Consume only normalized inputs. Reorders and reverted edits keep the
    /// base snapshot's source and cached view intact after net-write comparison.
    pub(super) fn publish(&mut self, id: &str, layout: T::Layout) {
        let Some(FunctionRecord::Domain(_)) = self.get(id) else {
            return;
        };
        self.transform(id, |record| {
            let FunctionRecord::Domain(value) = record else {
                unreachable!()
            };
            FunctionRecord::publish(value, layout)
        });
    }
}

/// A singleton uses the same projection boundary as an ordered collection.
fn publish_root<T>(record: &mut Arc<FunctionRecord<T>>, base: &FunctionRecord<T>)
where
    T: FunctionPayload<Layout = Option<Arc<<T as FunctionPayload>::Source>>>,
{
    if let FunctionRecord::Domain(value) = record.as_ref() {
        let published = FunctionRecord::publish(value.clone(), base.source_handle().cloned());
        if T::KEEP_SHARED_VIEW {
            if let FunctionRecord::Published { source, view } = &published {
                debug_assert!(T::project(source) == **value);
                let _ = view.set(value.clone());
            }
        }
        *record = Arc::new(published);
    }
}

impl Content {
    pub(super) fn publish_functions(&mut self, writes: &WriteSet, base: &DocumentState) {
        if writes.roots.contains(&RootDomain::Physics) {
            publish_root(&mut self.physics, &base.content.physics);
        }
        if writes.roots.contains(&RootDomain::Pose) {
            publish_root(&mut self.pose, &base.content.pose);
        }
        if writes.root_changed(RootDomain::Model3Settings) {
            publish_root(&mut self.model3_settings, &base.content.model3_settings);
        }
        if writes.root_changed(RootDomain::EditorState) {
            publish_root(&mut self.editor_state, &base.content.editor_state);
        }
        for write in writes.records() {
            if write.change == RecordChange::Deleted {
                continue;
            }
            // Stable definition and port IDs can come from a native graph.
            // Only freshly created records derive them from the domain ID.
            macro_rules! publish {
                ($field:ident) => {
                    self.$field
                        .publish(&write.id, base.content.$field.source_at(&write.id))
                };
            }
            match write.domain {
                RecordDomain::SceneBinding => publish!(scene_bindings),
                RecordDomain::BlendKeyTable => publish!(blend_key_tables),
                RecordDomain::BlendConstraint => publish!(blend_constraints),
                RecordDomain::BlendBinding => publish!(blend_bindings),
                RecordDomain::SkeletalConstraint => publish!(skeletal_constraints),
                RecordDomain::Expression => publish!(expressions),
                RecordDomain::Motion => publish!(motions),
                RecordDomain::Glue => publish!(glues),
                RecordDomain::Offscreen => publish!(offscreens),
                _ => {}
            }
        }
    }
}
