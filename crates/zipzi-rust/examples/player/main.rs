//! Interactive playback of a baked package. See the crate README for usage.
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The player example requires macOS and Metal.");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod player;
#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() -> player::Result<()> {
    objc2::rc::autoreleasepool(|_| player::run())
}
