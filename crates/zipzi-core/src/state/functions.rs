//! Transition between domain-shaped authoring inputs and immutable Function sources.
//! Only changed records pass through this boundary. A builder can contain raw
//! import coordinates until normalization has assigned the stable sample IDs.
use super::*;
use std::sync::OnceLock;

pub(crate) trait FunctionPayload: Clone + PartialEq {
    type Source: std::fmt::Debug + PartialEq;
    type Layout;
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
        if let Self::Published { source, .. } = self {
            *self = Self::from(T::project(source));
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

impl Content {
    pub(super) fn publish_functions(&mut self, writes: &WriteSet, base: &DocumentState) {
        for write in writes.records() {
            if write.change == RecordChange::Deleted {
                continue;
            }
            match write.domain {
                RecordDomain::SceneBinding => self.scene_bindings.publish(&write.id, ()),
                RecordDomain::BlendKeyTable => self.blend_key_tables.publish(&write.id, ()),
                RecordDomain::BlendConstraint => self.blend_constraints.publish(&write.id, ()),
                RecordDomain::BlendBinding => self.blend_bindings.publish(&write.id, ()),
                RecordDomain::Expression => self.expressions.publish(
                    &write.id,
                    base.content
                        .expressions
                        .get(&write.id)
                        .and_then(FunctionRecord::source)
                        .and_then(|s| s.scene.clone()),
                ),
                RecordDomain::Motion => self.motions.publish(
                    &write.id,
                    base.content
                        .motions
                        .get(&write.id)
                        .and_then(FunctionRecord::source_handle)
                        .cloned(),
                ),
                RecordDomain::Glue => self.glues.publish(&write.id, ()),
                RecordDomain::Offscreen => self.offscreens.publish(&write.id, ()),
                _ => {}
            }
        }
    }
}
