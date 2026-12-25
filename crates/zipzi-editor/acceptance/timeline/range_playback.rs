//! Synthetic production UI scenario, independent of optional licensed assets.
use super::super::harness::{Harness, command, update};
use super::common::{clip, drain, pointer, pointer_with_modifiers};
use anyhow::{Context as _, ensure};
use gpui_kit::{Modifiers, point, px, test::TestWindowExt};
use zipzi_editor_core::{AnimationPreviewMode, CommandId, Document, Editor};

pub(super) fn run() -> anyhow::Result<()> {
    let (document, _assets) = crate::test_fixture::timeline_range_document()?;
    let mut h = Harness::with_size(1320., 800.)?;
    update(&mut h, |view, window, cx| {
        view.replace_editor(Editor::from_document(document), cx);
        view.presentation.animation_clock_running = true;
        view.refresh_document(window, cx);
    })?;
    command(&mut h, CommandId::AnimationWorkspace)?;
    command(&mut h, CommandId::FitView)?;
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        let editor = &mut view.editor;
        let document = editor.active_id().context("synthetic document missing")?;
        let selection = editor
            .document()
            .unwrap()
            .motion_resources()
            .iter()
            .find(|resource| resource.name == "Range")
            .context("synthetic motion missing")?
            .selection
            .clone();
        editor.select_motion(document, selection)?;
        editor.set_animation_preview_mode(document, AnimationPreviewMode::Result)?;
        let expression = editor.document().unwrap().expression_resources()[0]
            .id
            .clone();
        editor.select_expression(document, expression)?;
        view.redraw(cx);
        Ok(())
    })??;
    drain(&mut h)?;
    let original = clip(&h);
    let ruler = h.cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.find("timeline-ruler").bounds()
    })?;
    let ruler_at = |frame: f32| {
        point(
            ruler.left() + ruler.size.width * (frame / 60.),
            ruler.center().y,
        )
    };
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    pointer_with_modifiers(&mut h, ruler_at(41.), 0, shift)?;
    pointer_with_modifiers(&mut h, ruler_at(20.), 1, shift)?;
    pointer_with_modifiers(&mut h, ruler_at(20.), 2, shift)?;
    let range = h
        .view
        .read_with(&h.cx, |v, _| v.editor.timeline_view().unwrap().loop_range())
        .context("range drag did not set endpoints")?;
    ensure!(range.enabled && range.start == 20. / 30. && range.end == 41. / 30.);

    h.cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("animation-play-pause", cx);
    })?;
    drain(&mut h)?;
    let start_pixels = h.capture()?;
    update(&mut h, |view, _, cx| {
        view.editor.advance_animation_clock_precise(0.45);
        view.redraw(cx);
    })?;
    drain(&mut h)?;
    ensure!(
        h.view.read_with(&h.cx, |v, _| v
            .editor
            .animation()
            .unwrap()
            .range_events()
            .count())
            == 1
    );
    let cue_pixels = h.capture()?;
    ensure!(
        cue_pixels != start_pixels,
        "range playback did not update the Metal canvas"
    );
    update(&mut h, |view, _, cx| {
        view.editor.advance_animation_clock_precise(1.0);
        view.redraw(cx);
    })?;
    drain(&mut h)?;
    let (position, wrapped) = h.view.read_with(&h.cx, |v, _| {
        let frame = v.animation_frame().unwrap();
        (
            frame.state.identity.range_progress.unwrap(),
            frame.state.snapshot.clone(),
        )
    });
    ensure!(position.cycle == 1 && position.local < 1.);
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("animation-play-pause", cx)
    })?;
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        view.editor
            .seek_timeline(view.editor.active_id().unwrap(), position.local)?;
        view.redraw(cx);
        Ok(())
    })??;
    drain(&mut h)?;
    h.view.read_with(&h.cx, |v, _| -> anyhow::Result<()> {
        let a = v.editor.animation().unwrap();
        let direct = a.presented.as_ref().unwrap();
        ensure!(wrapped.parameters == direct.parameters && wrapped.physics == direct.physics);
        ensure!(a.range_events().count() == 0);
        ensure!(v.editor.timeline_view().unwrap().loop_range() == Some(range));
        Ok(())
    })?;

    let toggle = h.cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let lane = window.find("timeline-ruler").bounds();
        window.click("animation-play-pause", cx);
        point(
            lane.left() + lane.size.width * (30. / 60.),
            lane.top() + px(4.),
        )
    })?;
    drain(&mut h)?;
    let shown_time = h.view.read_with(&h.cx, |v, _| {
        v.editor
            .animation()
            .unwrap()
            .presented
            .as_ref()
            .unwrap()
            .time
    });
    pointer(&mut h, toggle, 0)?;
    pointer(&mut h, toggle, 2)?;
    drain(&mut h)?;
    h.view.read_with(&h.cx, |v, _| -> anyhow::Result<()> {
        let a = v.editor.animation().unwrap();
        ensure!(a.playing && !a.is_range_playing());
        ensure!(a.presented.as_ref().unwrap().time == shown_time);
        ensure!(
            !v.editor
                .timeline_view()
                .unwrap()
                .loop_range()
                .unwrap()
                .enabled
        );
        Ok(())
    })?;
    update(&mut h, |view, _, cx| {
        view.editor
            .advance_animation_clock_precise(f64::from(shown_time) + 0.75);
        view.redraw(cx);
    })?;
    drain(&mut h)?;
    ensure!(
        h.view.read_with(&h.cx, |v, _| f64::from(
            v.editor.animation().unwrap().edit_time
        )) > range.end
    );
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("animation-play-pause", cx)
    })?;

    let temp = tempfile::tempdir()?;
    let path = temp.path().join("range.zipzi");
    let save = update(&mut h, |v, _, _| {
        v.editor
            .prepare_save(v.editor.active_id().unwrap(), &path, false)
    })??;
    let mut completion = save.run();
    update(&mut h, |v, _, _| v.editor.finish_save(&mut completion))??;
    let reopened = Document::open(&path)?;
    ensure!(reopened.motion_definition(&original.id).as_deref() == Some(&original));
    let mut fresh = Editor::from_document(reopened);
    fresh.set_workspace(zipzi_editor_core::LayoutTemplate::Animation)?;
    let selection = fresh
        .document()
        .unwrap()
        .motion_resources()
        .iter()
        .find(|resource| resource.name == "Range")
        .unwrap()
        .selection
        .clone();
    fresh.select_motion(fresh.active_id().unwrap(), selection)?;
    ensure!(fresh.timeline_view().unwrap().loop_range().is_none());
    println!("PASS Timeline synthetic range acceptance (Metal playback, save/reopen)");
    Ok(())
}
