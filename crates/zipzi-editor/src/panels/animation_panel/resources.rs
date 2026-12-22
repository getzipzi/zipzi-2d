use super::*;
use zipzi_editor_core::{DocumentId, ObjectRef};
// Extending a selection uses visible list order. It never starts playback or a preview.
pub(super) fn select_rows(
    editor: &mut zipzi_editor_core::Editor,
    document: DocumentId,
    row: &ObjectRef,
    modifiers: Modifiers,
    visible: &[ObjectRef],
    anchor: Option<&ObjectRef>,
) -> anyhow::Result<()> {
    if !row.kind.is_library_object()
        || !(modifiers.shift || crate::settings::primary_modifier(modifiers))
    {
        if editor
            .workspace_selection()
            .iter()
            .any(|o| o.kind.is_library_object())
        {
            editor.select_workspace_objects(document, vec![])?;
        }
        return editor.inspect_authoring_object(document, row.clone());
    }
    let section = row.kind.asset_kind().unwrap();
    let target = zipzi_editor_core::CommandTarget::AnimationLibrary { document, section };
    let objects = crate::authoring::object_clipboard::extend_selection(
        editor.object_clipboard_selection(target).into_owned(),
        row,
        modifiers,
        visible,
        anchor,
    );
    editor.select_workspace_objects(document, objects)
}
