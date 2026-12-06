//! Document inspector visibility.
use super::*;

pub(super) const PROVIDER: InspectorAdapter = InspectorAdapter {
    show_readonly: |field| {
        !matches!(
            field.split('.').next(),
            Some("export_settings" | "source_canvas")
        )
    },
    ..InspectorAdapter::DEFAULT
};
