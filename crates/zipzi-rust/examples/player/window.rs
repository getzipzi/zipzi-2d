//! Main-thread AppKit event loop and transport controls.
use crate::player::Result;
use objc2::{msg_send, rc::autoreleasepool, runtime::AnyObject, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions as Resize,
    NSBackingStoreType, NSBezelStyle, NSButton, NSButtonType, NSEventMask, NSEventModifierFlags,
    NSEventType, NSPopUpButton, NSScreen, NSSlider, NSTextField, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize, NSString};
use std::time::Instant;
use zipzi_render_metal::metal::MetalLayerRef;
use zipzi_rust::{MotionHandle, MotionPlan};

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

#[derive(Default)]
struct Transport {
    seconds: f64,
    paused: bool,
    dragging: bool,
}

impl Transport {
    fn scrub(&mut self, x: f64, width: f64, knob: f64, duration: f64) {
        let fraction = ((x - knob / 2.) / (width - knob)).clamp(0., 1.);
        self.seconds = fraction * duration;
    }

    fn update(&mut self, elapsed: f64, duration: f64) {
        if !self.paused && !self.dragging && duration > 0. {
            self.seconds = (self.seconds + elapsed) % duration;
        }
    }
}

pub fn run(
    title: &str,
    layer: &MetalLayerRef,
    clips: &[(MotionHandle, &MotionPlan)],
    mut selected: usize,
    mut draw: impl FnMut(usize, u64) -> Result<bool>,
) -> Result<()> {
    let mtm = MainThreadMarker::new().ok_or("AppKit requires the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.finishLaunching();
    let screen = NSScreen::mainScreen(mtm)
        .ok_or("No display")?
        .visibleFrame()
        .size;
    let width = (screen.width * 0.9)
        .min((screen.height - 128.) * 16. / 9.)
        .min(1440.);
    let height = width * 9. / 16.;
    // SAFETY: AppKit is running on the main thread. Rust owns the retained window.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect(0., 0., width, height + 50.),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str(&format!(
        "{title} — Zipzi Rust · Metal"
    )));
    window.setContentMinSize(NSSize::new(600., 380.));
    let root = window.contentView().ok_or("Missing content view")?;
    let canvas = NSView::initWithFrame(NSView::alloc(mtm), rect(0., 50., width, height));
    canvas.setAutoresizingMask(Resize::ViewWidthSizable | Resize::ViewHeightSizable);
    // SAFETY: metal-rs wraps a CAMetalLayer, which NSView retains as its backing layer.
    unsafe {
        let ptr = layer as *const MetalLayerRef as *mut AnyObject;
        let _: () = msg_send![&*canvas, setLayer: ptr];
    }
    canvas.setWantsLayer(true);
    root.addSubview(&canvas);

    let button = NSButton::new(mtm);
    button.setFrame(rect(10., 10., 76., 30.));
    button.setButtonType(NSButtonType::Toggle);
    button.setBezelStyle(NSBezelStyle::Push);
    button.setTitle(&NSString::from_str("Pause"));
    button.setAlternateTitle(&NSString::from_str("Play"));
    root.addSubview(&button);
    let menu = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        rect(90., 10., 192., 30.),
        false,
    );
    for (i, (_, clip)) in clips.iter().enumerate() {
        // AppKit discards duplicate titles. Keep one menu entry per motion handle.
        let name = if clip.name().is_empty() {
            clip.id()
        } else {
            clip.name()
        };
        menu.addItemWithTitle(&NSString::from_str(&format!("{}. {name}", i + 1)));
    }
    menu.selectItemAtIndex(selected as isize);
    root.addSubview(&menu);
    let slider = NSSlider::new(mtm);
    slider.setFrame(rect(294., 14., width - 440., 22.));
    slider.setAutoresizingMask(Resize::ViewWidthSizable);
    slider.setMinValue(0.);
    slider.setMaxValue(1.);
    root.addSubview(&slider);
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    label.setFrame(rect(width - 132., 16., 126., 18.));
    label.setAutoresizingMask(Resize::ViewMinXMargin);
    root.addSubview(&label);

    window.center();
    window.makeKeyAndOrderFront(None);
    app.activate();
    let mut transport = Transport::default();
    let mut last = Instant::now();
    let mut presented = None;
    while window.isVisible() || window.isMiniaturized() {
        autoreleasepool(|_| -> Result<()> {
            let now = Instant::now();
            let duration = f64::from(clips[selected].1.duration());
            transport.update((now - last).as_secs_f64(), duration);
            last = now;
            let tick = (transport.seconds * 60.).floor() as u64;
            let scale = window.backingScaleFactor();
            let size = canvas.bounds().size;
            let w = (size.width * scale).round();
            let h = (size.height * scale).round();
            let key = (selected, tick, w, h);
            if !window.isMiniaturized() && presented != Some(key) {
                let mut pixels = layer.drawable_size();
                if (pixels.width, pixels.height) != (w, h) {
                    layer.set_contents_scale(scale);
                    pixels.width = w;
                    pixels.height = h;
                    layer.set_drawable_size(pixels);
                }
                if draw(selected, tick)? {
                    presented = Some(key);
                }
                slider.setDoubleValue(if duration > 0. {
                    transport.seconds / duration
                } else {
                    0.
                });
                label.setStringValue(&NSString::from_str(&format!(
                    "{:.2} / {duration:.2}",
                    transport.seconds
                )));
            }
            app.updateWindows();
            // Wait only for the remainder of the frame, waking early on user input.
            let timeout = if transport.paused || window.isMiniaturized() {
                0.1
            } else {
                (1. / 60. - now.elapsed().as_secs_f64()).max(0.)
            };
            let until = NSDate::dateWithTimeIntervalSinceNow(timeout);
            // SAFETY: this is Foundation's constant default run loop mode.
            let mode = unsafe { NSDefaultRunLoopMode };
            let Some(mut event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                mode,
                true,
            ) else {
                return Ok(());
            };
            let kind = event.r#type();
            if kind == NSEventType::KeyDown {
                if event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Command)
                    && matches!(event.keyCode(), 12 | 13)
                {
                    // Cmd-Q or Cmd-W
                    window.close();
                    return Ok(());
                }
                if event.keyCode() == 49 {
                    // Space
                    if !event.isARepeat() {
                        transport.paused = !transport.paused;
                        button.setState(transport.paused.into());
                        last = Instant::now();
                    }
                    return Ok(());
                }
            }
            // Track the thumb here so the render loop keeps running during a drag.
            if kind == NSEventType::LeftMouseDown && event.windowNumber() == window.windowNumber() {
                let point = slider.convertPoint_fromView(event.locationInWindow(), None);
                transport.dragging = slider.mouse_inRect(point, slider.bounds());
            }
            if transport.dragging
                && matches!(
                    kind,
                    NSEventType::LeftMouseDown
                        | NSEventType::LeftMouseDragged
                        | NSEventType::LeftMouseUp
                )
            {
                // A backward seek replays the timeline. Sample only the latest
                // pending position, stopping at the end of this gesture.
                while event.r#type() != NSEventType::LeftMouseUp {
                    let Some(next) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                        NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp,
                        Some(&NSDate::distantPast()),
                        mode,
                        true,
                    ) else {
                        break;
                    };
                    event = next;
                }
                let x = slider
                    .convertPoint_fromView(event.locationInWindow(), None)
                    .x;
                transport.scrub(
                    x,
                    slider.bounds().size.width,
                    slider.knobThickness(),
                    duration,
                );
                transport.dragging = event.r#type() != NSEventType::LeftMouseUp;
                last = Instant::now();
                return Ok(());
            }
            app.sendEvent(&event);
            let paused = button.state() != 0;
            if paused != transport.paused {
                transport.paused = paused;
                last = Instant::now();
            }
            if let Ok(index) = usize::try_from(menu.indexOfSelectedItem()) {
                if selected != index {
                    selected = index;
                    transport.seconds = 0.;
                    last = Instant::now();
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_clamps_to_clip_endpoints_when_dragging_outside_the_slider() {
        let mut clock = Transport::default();
        clock.scrub(120., 100., 20., 2.);
        assert_eq!(clock.seconds, 2.);
        clock.scrub(-12., 100., 20., 2.);
        assert_eq!(clock.seconds, 0.);
    }

    #[test]
    fn pause_and_scrub_hold_the_position_then_resume_and_loop() {
        let mut clock = Transport::default();
        clock.update(0.5, 2.);
        clock.paused = true;
        clock.update(1., 2.);
        assert_eq!(clock.seconds, 0.5);
        clock.dragging = true;
        clock.paused = false;
        clock.scrub(80., 100., 20., 2.);
        clock.update(1., 2.);
        assert_eq!(clock.seconds, 1.75);
        clock.dragging = false;
        clock.update(0.5, 2.);
        assert_eq!(clock.seconds, 0.25);
    }
}
