use anyhow::{Context, Result, ensure};
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, runtime::AnyObject};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use zipzi_editor_core::{
    AnimationEvaluator, AnimationPlayback, AnimationPreviewMode, Document, Editor, LayoutTemplate,
    MotionSelection, ViewportId, ViewportMetrics, ViewportTransform,
};
use zipzi_editor_render::{MetalSceneRenderer, MetalTargetConfig};
use zipzi_render_metal::metal::{
    Device, MTLCommandBufferStatus, MTLOrigin, MTLPixelFormat, MTLSize, MetalLayer, MetalLayerRef,
};

struct Scene {
    editor: Editor,
    actor: AnimationPlayback,
    transform: ViewportTransform,
    duration: f32,
}
fn load(path: &Path) -> Result<Scene> {
    let doc = Document::open(&path.canonicalize()?)?;
    let model = doc.skeletal_document();
    let clip_id = model.motion_order().first().context("no motion")?.clone();
    let duration = model.motion(&clip_id).unwrap().duration;
    let mut editor = Editor::from_document(doc);
    editor.set_workspace(LayoutTemplate::Modeling)?;
    for kind in LayoutTemplate::ALL {
        editor.register_primary_viewport(ViewportId::new(), kind)?;
    }
    let metrics = ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    };
    editor.set_canvas_metrics(metrics);
    let id = editor.active_id().unwrap();
    editor.enter_setup(id)?;
    let transform = ViewportTransform::new(metrics, editor.preview()?.view).unwrap();
    let motion = MotionSelection {
        clip_id,
        entry: None,
    };
    editor.select_motion(id, motion.clone())?;
    let mode = AnimationPreviewMode::Result;
    editor.set_animation_preview_mode(id, mode)?;
    let request = editor.animation_request().context("missing request")?;
    ensure!(
        request.expressions.is_empty()
            && request.function.is_none()
            && request.clip_filter.is_none(),
        "expected unfiltered playback"
    );
    let actor = request
        .source
        .playback(&motion, mode, request.motion_fades)?;
    Ok(Scene {
        editor,
        actor,
        transform,
        duration,
    })
}

pub fn run() -> Result<()> {
    let paths: Vec<_> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    ensure!(!paths.is_empty(), "expected native projects");
    // Two rounds exchange full and compact routes. Repeat paired rounds
    // for device retirement measurements without changing model order.
    let pairs = std::env::var("ZIPZI_PLAYBACK_WINDOW_PAIRS")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(1);
    let rounds = pairs
        .checked_mul(2)
        .filter(|&n| n > 0)
        .context("expected positive window pair count")?;
    let mtm = MainThreadMarker::new().context("main thread required")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    let runloop = objc2_foundation::NSRunLoop::currentRunLoop();
    let pump = |delay| {
        runloop.runUntilDate(&objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(
            delay,
        ))
    };
    let device = Device::system_default().context("no Metal device")?;
    let queue = device.new_command_queue();
    let config = MetalTargetConfig {
        width: 640,
        height: 480,
        format: MTLPixelFormat::BGRA8Unorm,
    };
    let mut renderer = MetalSceneRenderer::new(device.clone(), config)?;
    let layer = MetalLayer::new();
    layer.set_device(&device);
    layer.set_pixel_format(config.format);
    layer.set_framebuffer_only(false);
    layer.set_presents_with_transaction(false);
    let rect = NSRect::new(NSPoint::new(48., 48.), NSSize::new(640., 480.));
    // SAFETY: AppKit is initialized on the main thread. The retained window
    // must not release itself on close. NSView retains the CAMetalLayer.
    let window = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        );
        w.setReleasedWhenClosed(false);
        let content = w.contentView().context("no content view")?;
        let ptr = layer.as_ref() as *const MetalLayerRef as *mut AnyObject;
        let _: () = msg_send![&*content,setLayer:ptr];
        content.setWantsLayer(true);
        w
    };
    window.setTitle(&NSString::from_str("Zipzi playback measurement"));
    window.orderFrontRegardless();
    window.display();
    let mut size = layer.drawable_size();
    size.width = 640.;
    size.height = 480.;
    layer.set_drawable_size(size);
    // SAFETY: flush the main thread's pending Core Animation transaction
    // before waiting for the first drawable outside the normal event loop.
    unsafe {
        let _: () = msg_send![objc2::class!(CATransaction), flush];
    }
    app.updateWindows();
    pump(0.05);
    eprintln!(
        "window visible {} occlusion {:?}, drawable {:?}",
        window.isVisible(),
        window.occlusionState(),
        layer.drawable_size()
    );
    let mut presented = 0;
    println!("round,model,tick,route,load_us,submit_us,complete_us,presented_s,texture_bytes");
    for round in 0..rounds {
        let (active_bytes, texture_bytes) = objc2::rc::autoreleasepool(|_| -> Result<_> {
            let mut scenes = vec![];
            for path in &paths {
                let start = Instant::now();
                let scene = load(path)?;
                scenes.push((
                    scene,
                    start.elapsed().as_micros(),
                    AnimationEvaluator::default(),
                ));
            }
            for tick in 0..30 {
                for (model, (scene, load_us, evaluator)) in scenes.iter_mut().enumerate() {
                    let local = (tick as f32 / 60.).min(scene.duration);
                    let id = scene.editor.active_id().unwrap();
                    scene.editor.seek_timeline(id, local)?;
                    let request = scene
                        .editor
                        .animation_request()
                        .context("missing request")?;
                    let compact = (round + model) % 2 == 0;
                    objc2::rc::autoreleasepool(|_| -> Result<()> {
                        let drawable = layer.next_drawable().context("no drawable")?;
                        let start = Instant::now();
                        let frame = if compact {
                            let sample = scene.actor.sample(request.identity.time)?;
                            renderer.submit_playback(&queue, config, sample, scene.transform)?
                        } else {
                            let full = evaluator.evaluate(&request, |_, _| true)?;
                            renderer.submit_transformed(
                                &queue,
                                config,
                                &full.scene,
                                scene.transform,
                            )?
                        };
                        let command = queue.new_command_buffer();
                        let blit = command.new_blit_command_encoder();
                        let origin = MTLOrigin { x: 0, y: 0, z: 0 };
                        blit.copy_from_texture(
                            &frame.image,
                            0,
                            0,
                            origin,
                            MTLSize {
                                width: 640,
                                height: 480,
                                depth: 1,
                            },
                            drawable.texture(),
                            0,
                            0,
                            origin,
                        );
                        blit.end_encoding();
                        command.present_drawable(drawable);
                        command.commit();
                        let submitted = start.elapsed();
                        command.wait_until_completed();
                        let completed = start.elapsed();
                        ensure!(
                            command.status() == MTLCommandBufferStatus::Completed
                                && frame.command.as_ref().is_some_and(
                                    |c| c.status() == MTLCommandBufferStatus::Completed
                                ),
                            "Metal submission failed"
                        );
                        while drawable.presented_time() == 0.
                            && start.elapsed() < Duration::from_millis(120)
                        {
                            pump(0.001);
                        }
                        let time = drawable.presented_time();
                        ensure!(
                            round != 0 || tick < 4 || presented > 0,
                            "no display acknowledgement after four ticks"
                        );
                        if time > 0. {
                            presented += 1;
                        }
                        let route = if compact { "compact" } else { "full" };
                        println!(
                            "{round},{model},{tick},{route},{},{},{},{time},{}",
                            if tick == 0 { *load_us } else { 0 },
                            submitted.as_micros(),
                            completed.as_micros(),
                            renderer.stats().2
                        );
                        Ok(())
                    })?;
                }
            }
            let active = (device.current_allocated_size(), renderer.stats().2);
            drop(scenes);
            renderer.retain_cached_textures(&Default::default())?;
            ensure!(renderer.stats().2 == 0, "texture cache did not drain");
            Ok(active)
        })?;
        // All submissions above completed. Sample after autorelease and
        // outside the frame timer. Renderer and drawable pool are still live.
        let rss = std::process::Command::new("/bin/ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()?;
        ensure!(rss.status.success(), "could not read resident memory");
        let rss = std::str::from_utf8(&rss.stdout)?.trim().parse::<u64>()? * 1024;
        eprintln!(
            "retired,{round},{texture_bytes},{},{active_bytes},{},{rss}",
            renderer.stats().2,
            device.current_allocated_size()
        );
    }
    window.orderOut(None);
    window.close();
    drop(renderer);
    eprintln!("after_renderer_drop,{}", device.current_allocated_size());
    eprintln!("Presented {presented}/{} frames", 30 * rounds * paths.len());
    ensure!(presented > 0, "no confirmed presentations");
    Ok(())
}
