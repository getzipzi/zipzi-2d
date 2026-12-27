fn main() {
    let client = "../zipzi-python/client/pyproject.toml";
    println!("cargo:rerun-if-changed={client}");
    let metadata: toml::Value = std::fs::read_to_string(client).unwrap().parse().unwrap();
    let project = &metadata["project"];
    println!(
        "cargo:rustc-env=ZIPZI_PYTHON_VERSION={}",
        project["version"].as_str().unwrap()
    );
    println!(
        "cargo:rustc-env=ZIPZI_PYTHON_REQUIRES={}",
        project["requires-python"].as_str().unwrap()
    );
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ZIPZI_UPDATE_URL");
    println!("cargo:rerun-if-env-changed=ZIPZI_UPDATE_PUBLIC_KEY");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Unoptimized GPUI playback callbacks can exceed the MSVC 1 MiB main stack.
        // Reserve address space only; leave the initial commit and release builds alone.
        if std::env::var("PROFILE").as_deref() == Ok("debug")
            && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        {
            println!("cargo:rustc-link-arg-bin=zipzi-editor=/STACK:67108864");
        }
        println!("cargo:rerun-if-changed=assets/windows/editor.rc");
        println!("cargo:rerun-if-changed=assets/windows/editor.manifest");
        println!("cargo:rerun-if-changed=assets/app-icons/zipzi-editor.ico");
        embed_resource::compile("assets/windows/editor.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed Editor Windows resources");
    }
}
