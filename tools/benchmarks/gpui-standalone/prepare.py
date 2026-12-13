"""Build isolated, instrumented packages. Never edit vendor or the Cargo registry."""

import argparse
import io
import os
import shutil
import subprocess
import tarfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = ROOT / "target/gpui-eval"
KIT = "e4017e99e9bf629be9122f70dd29906b9c702b71"
OLD = "507e82b8115ac73af92b7d3856501f9d7b73b2c9"
# Last editor revision with the patched Fast 0.1.7 and its Metal callback ABI.
BASE_REV = "c04566d06e5273b06a1740ca70fb926521fcad5d"

CLOCK = """
#[doc(hidden)]
pub static PROBE_STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[doc(hidden)]
pub fn probe_time() -> f64 {
    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" { fn CACurrentMediaTime() -> f64; }
    // SAFETY: QuartzCore's monotonic host clock takes no arguments.
    unsafe { CACurrentMediaTime() }
}
"""
START = """let step = crate::PROBE_STEP.load(std::sync::atomic::Ordering::Relaxed);
        let t_probe = crate::probe_time();"""
END = """let elapsed_probe = crate::probe_time() - t_probe;
        if step != 0 { println!("DRAW {step} {t_probe:.9} {elapsed_probe:.9}"); }
        arena_scope.exit(&cx.element_arena)"""

MODERN = """
        let step = gpui::PROBE_STEP.load(std::sync::atomic::Ordering::Relaxed);
        if step != 0 {
            let gpu = RcBlock::new(move |cmd: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                // SAFETY: Metal passes the live command buffer to this completion block.
                let cmd = unsafe { cmd.as_ref() };
                println!("GPU {step} {:.9} {:.9} {}",cmd.GPUStartTime(),cmd.GPUEndTime(),cmd.status().0);
            });
            let shown = RcBlock::new(move |d: ptr::NonNull<ProtocolObject<dyn MTLDrawable>>| {
                // SAFETY: Metal passes a live drawable to this callback.
                println!("SHOW {step} {:.9}",unsafe { d.as_ref() }.presentedTime());
            });
            // SAFETY: The Metal objects copy the typed blocks before returning.
            unsafe {
                command_buffer.addCompletedHandler(RcBlock::as_ptr(&gpu));
                drawable.addPresentedHandler(RcBlock::as_ptr(&shown));
            }
        }
"""
LEGACY = """
        let step = gpui::PROBE_STEP.load(std::sync::atomic::Ordering::Relaxed);
        if step != 0 {
            let gpu = RcBlock::new(move |raw: *mut AnyObject| {
                // SAFETY: Metal passes its live command buffer, as in the adjacent trace handler.
                unsafe {
                    let cmd = metal::CommandBufferRef::from_ptr(raw.cast());
                    let start: f64 = objc2::msg_send![&*raw, GPUStartTime];
                    let end: f64 = objc2::msg_send![&*raw, GPUEndTime];
                    println!("GPU {step} {start:.9} {end:.9} {}",cmd.status() as u64);
                }
            });
            let shown = RcBlock::new(move |raw: *mut AnyObject| {
                // SAFETY: Metal passes the live drawable to its presented callback.
                let d = unsafe { metal::DrawableRef::from_ptr(raw.cast()) };
                println!("SHOW {step} {:.9}",d.presented_time());
            });
            // SAFETY: Same Objective-C block ABI as Zipzi's existing Metal trace handlers.
            unsafe {
                command_buffer.add_completed_handler(&*RcBlock::as_ptr(&gpu).cast());
                drawable.add_presented_handler(&*RcBlock::as_ptr(&shown).cast());
            }
        }
"""


def insert(path, marker, replacement):
    text = path.read_text()
    if text.count(marker) != 1:
        raise ValueError(f"Expected one timing hook for {marker!r} in {path}")
    path.write_text(text.replace(marker, replacement))


def extract_baseline(output):
    baseline = output / "baseline"
    snapshot = subprocess.check_output(
        ["git", "archive", "--format=tar", BASE_REV, "Cargo.toml", "Cargo.lock", "vendor"],
        cwd=ROOT,
    )
    baseline.mkdir(parents=True)
    with tarfile.open(fileobj=io.BytesIO(snapshot)) as archive:
        archive.extractall(baseline, filter="data")
    return baseline


def prepare(side, kit, locks, baseline):
    d = baseline.parent / side
    d.mkdir(parents=True)
    (d / "src").mkdir(exist_ok=True)
    manifest = d / "Cargo.toml"
    if side == "base":
        dep = f'git = "https://github.com/longbridge/gpui-kit", rev = "{OLD}", features = ["gpui-fast"]'
    else:
        dep = f'path = "{kit}/crates/kit"'
        if side == "fast":
            dep += ', default-features = false, features = ["gpui-fast", "component", "assets", "x11"]'
    text = f"""[workspace]
[package]
name = "probe-{side}"
version = "0.1.0"
edition = "2024"
[features]
legacy = []
default = {'["legacy"]' if side == "base" else "[]"}
[dependencies]
gpui-kit = {{ {dep} }}
"""
    if side == "base":
        patches = (baseline / "Cargo.toml").read_text().partition("[patch.crates-io]")[2]
        text += "\n[patch.crates-io]" + patches.replace(
            'path = "vendor/', 'path = "../baseline/vendor/'
        )
    manifest.write_text(text)
    shutil.copy(baseline / "Cargo.lock", d)
    shutil.copy(HERE / "main.rs", d / "src")
    cargo = [
        "cargo",
        "tree",
        "--manifest-path",
        str(manifest),
        "-e",
        "normal",
        "--prefix",
        "none",
    ]
    names = (
        ["gpui", "gpui_platform_apple"]
        if side == "official"
        else ["gpui-fast", "gpui-fast-apple"]
    )
    if side != "base":
        text += "\n[patch.crates-io]\n"
    for name in names:
        if side == "base":
            src = baseline / "vendor" / name
            text = text.replace(f'path = "../baseline/vendor/{name}"', f'path = "{name}"')
        else:
            version = "0.3.0" if side == "official" else "0.1.22"
            cache = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
            registry = cache / "registry/src"
            pattern = f"index.crates.io-*/{name}-{version}"
            if not any(registry.glob(pattern)):
                subprocess.run(
                    ["cargo", "info", "--registry", "crates-io", f"{name}@{version}"],
                    cwd=d,
                    check=True,
                )
            (src,) = registry.glob(pattern)
            text += f'{name} = {{ path = "{name}" }}\n'
        dst = d / name
        shutil.copytree(src, dst)
    core = d / names[0] / "src"
    with (core / "gpui.rs").open("a") as f:
        f.write(CLOCK)
    marker = "pub fn draw(&mut self, cx: &mut App) -> ArenaClearNeeded {"
    insert(core / "window.rs", marker, marker + "\n        " + START)
    insert(core / "window.rs", "arena_scope.exit(&cx.element_arena)", END)
    marker = "        if self.presents_with_transaction {"
    insert(
        d / names[1] / "src/metal_renderer.rs",
        marker,
        (LEGACY if side == "base" else MODERN) + marker,
    )
    manifest.write_text(text)
    if locks:
        shutil.copy(locks / side / "Cargo.lock", d / "Cargo.lock")
        cargo.append("--locked")
    tree = subprocess.check_output(cargo)
    (d / "tree.txt").write_bytes(tree)
    for name in names:
        if f"({d / name})".encode() not in tree:
            raise ValueError(f"Cargo did not select the instrumented {name} in {d}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("kit", type=Path)
    parser.add_argument("--output", type=Path, default=OUT)
    parser.add_argument(
        "--locks",
        type=Path,
        help="Directory containing base, official, fast Cargo.lock snapshots",
    )
    args = parser.parse_args()
    kit = args.kit.resolve()
    if subprocess.check_output(["git", "-C", kit, "rev-parse", "HEAD"], text=True).strip() != KIT:
        parser.error(f"Expected GPUI Kit revision {KIT}")
    output = args.output.resolve()
    if output.exists():
        parser.error(f"{output} already exists. Choose a fresh --output directory.")
    baseline = extract_baseline(output)
    for side in ("official", "base", "fast"):
        prepare(side, kit, args.locks, baseline)
