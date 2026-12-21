//! End-to-end native presentation probe. No synthetic user input or changes to
//! the user's editor. The temporary window does not become the key window.
#[cfg(target_os = "macos")]
#[path = "macos/playback_window.rs"]
mod native;
#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    objc2::rc::autoreleasepool(|_| native::run())
}
#[cfg(not(target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("This CAMetalLayer probe requires macOS")
}
