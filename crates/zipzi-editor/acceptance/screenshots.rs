//! Pixel sensitivity checks for the real editor, including its asynchronous Metal preview.
#![cfg(target_os = "macos")]

use std::path::PathBuf;

use super::harness::Harness;

mod animation_scene;
mod bone_under_warp;
mod brush_scene;
mod common;
mod curve_authoring_scene;
mod deformer_original_scene;
mod deletion_scene;
mod dock_and_layout;
mod external_status_scene;
mod function_playback;
mod function_scene;
mod glue_scene;
mod hierarchy_guides;
mod load_status_scene;
mod manual_mesh_scene;
mod mesh_generation_scene;
mod modeling_scene;
mod parameter_pad_scene;
mod parameter_toolbar_scene;
mod physics_scene;
mod properties_scene;
mod rig_authoring_scene;
mod themes_scene;
mod timeline_scene;
mod toolbar_scene;
mod transfer_scene;
mod viewports_scene;
mod warp_authoring_scene;
mod warp_scene;

pub(super) fn run() -> anyhow::Result<()> {
    anyhow::ensure!(
        std::env::var_os("ZIPZI_DEV_SESSION_DIR").is_none(),
        "Unset ZIPZI_DEV_SESSION_DIR to keep screenshots isolated from development sessions"
    );
    let directory = std::env::var_os("ZIPZI_SCREENSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/headless-screenshots")
        });
    std::fs::create_dir_all(&directory)?;
    match std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() {
        Ok("onion-skin") => return timeline_scene::onion_screenshots(&directory),
        Ok("function-playback") => return function_playback::run(&directory, "layout-default"),
        Ok("function-playback-modeling") => {
            return function_playback::run(&directory, "layout-modeling");
        }
        Ok("function-workbench") => return function_scene::run(&directory),
        _ => {}
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("hierarchy-guides") {
        return hierarchy_guides::run(&directory);
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("rig-authoring") {
        return rig_authoring_scene::run(&directory);
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("curve-authoring") {
        curve_authoring_scene::run(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("mesh-edit-details") {
        manual_mesh_scene::details(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("glue") {
        glue_scene::run(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("brush-selection") {
        brush_scene::run(&directory)?;
        println!("Weighted brush selection screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("bone-under-warp") {
        bone_under_warp::run(&directory)?;
        println!("Bone interaction screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("part-offscreen") {
        properties_scene::part_offscreen(&directory)?;
        println!("Part offscreen screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("deformer-original") {
        deformer_original_scene::run(&directory)?;
        println!("Deformer original screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("warp-keep-children") {
        warp_authoring_scene::run_keep_children(&directory)?;
        println!("Warp keep-children screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("warp-authoring") {
        warp_authoring_scene::run(&directory)?;
        println!("Warp authoring screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("warp") {
        warp_scene::run(&directory)?;
        println!("Warp interaction screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("deletion") {
        deletion_scene::run(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("load-status") {
        load_status_scene::run(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("external-status") {
        external_status_scene::run(&directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("mesh-generation") {
        let mut harness = Harness::new()?;
        mesh_generation_scene::mesh_generation_screenshots(&mut harness, &directory)?;
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("parameter-pad") {
        parameter_pad_scene::run(&directory)?;
        println!("Linked parameter pad screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("manual-mesh") {
        manual_mesh_scene::run(&directory)?;
        println!("Manual mesh native interaction screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("parameter-toolbar") {
        parameter_toolbar_scene::run(&directory)?;
        println!("Parameter toolbar sizing and SVG screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("toolbar") {
        toolbar_scene::run(&directory)?;
        println!("Viewport toolbar Metal screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("physics") {
        physics_scene::run(&directory)?;
        println!("Physics panel screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("themes") {
        themes_scene::run(&directory)?;
        println!("Color theme selection screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("animation-export") {
        return animation_scene::export_framing(&directory);
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("transfer") {
        transfer_scene::run(&directory)?;
        println!("Export settings screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("properties") {
        properties_scene::run(&directory)?;
        println!("Properties form screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("compact-popups") {
        dock_and_layout::compact_popup_screenshots(&directory)?;
        println!("Compact popup density and scale screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("titlebar") {
        dock_and_layout::titlebar_screenshots(&directory)?;
        println!("Title bar project and empty-state screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("compact") {
        dock_and_layout::compact_screenshots(&directory)?;
        println!("Compact density, scale and Metal corner screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("workspace-layouts") {
        return dock_and_layout::workspace_layout_screenshots(&directory);
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("dock") {
        dock_and_layout::dock_screenshots(&directory)?;
        println!("Dock Metal screenshots passed.");
        return Ok(());
    }
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("timeline") {
        timeline_scene::timeline_screenshots(&directory)?;
        println!("Timeline Metal screenshots passed.");
        return Ok(());
    }

    viewports_scene::viewport_screenshots(&directory)?;
    if std::env::var("ZIPZI_SCREENSHOT_SCENE").as_deref() == Ok("viewports") {
        println!("Dual viewport Metal screenshots passed.");
        return Ok(());
    }
    modeling_scene::empty_titlebar_screenshots(&directory)?;
    animation_scene::animation_scrubbing_presents_frames_before_release()?;
    let mut harness = Harness::new()?;
    modeling_scene::modeling_and_parameters_screenshots(&mut harness, &directory)?;
    mesh_generation_scene::mesh_generation_screenshots(&mut harness, &directory)?;
    animation_scene::animation_playback_screenshots(&mut harness, &directory)?;
    animation_scene::animation_replacement_keeps_canvas(&mut harness)?;
    animation_scene::animation_panel_review_screenshots(&mut harness, &directory)?;
    println!("Headless editor screenshots passed (real Metal, no native window).");
    Ok(())
}
