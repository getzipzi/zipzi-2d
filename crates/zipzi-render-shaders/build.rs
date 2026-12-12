use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=src/extended_blend.wgsl");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let equations = fs::read_to_string("src/extended_blend.wgsl")?;
    println!("cargo::rerun-if-changed=src/draw.wgsl");
    let draw = fs::read_to_string("src/draw.wgsl")?;
    // Keep the native Metal hue of nearly gray inputs. The other two backends
    // historically clamp the divisor to 1e-6. Specialize before translation.
    let source = |floor: &str, factored: bool| {
        format!(
            "const SATURATION_FLOOR: f32 = {floor};\n\
             const FACTORED_SCREEN: bool = {factored};\n{equations}\n{draw}"
        )
    };
    if cfg!(feature = "wgsl") {
        fs::write(out.join("blend.wgsl"), source("1e-6", false))?;
    }
    #[cfg(feature = "msl")]
    {
        use naga::back::msl;
        let (module, info) = parse(&source("0.0", false))?;
        let (code, _) =
            msl::write_string(&module, &info, &Default::default(), &Default::default())?;
        fs::write(out.join("blend.metal"), code)?;
    }
    #[cfg(feature = "hlsl")]
    {
        use naga::back::hlsl;
        let (module, info) = parse(&source("1e-6", true))?;
        let options = hlsl::Options {
            shader_model: hlsl::ShaderModel::V5_0,
            ..Default::default()
        };
        let mut code = String::new();
        hlsl::Writer::new(&mut code, &options, &Default::default()).write(&module, &info, None)?;
        fs::write(out.join("blend.hlsl"), code)?;
    }
    Ok(())
}

#[cfg(any(feature = "msl", feature = "hlsl"))]
fn parse(source: &str) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(source))?;
    Ok((module, info))
}
