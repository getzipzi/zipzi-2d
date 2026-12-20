#![cfg(feature = "gpu")]

use std::{fs, path::PathBuf};
use zipzi_rust::{
    gpu::{Batch, Skinning, WgpuContext},
    Model,
};

fn compare(ctx: &WgpuContext, model: Model) {
    let clip = model
        .compile_rig(&model.document().motion_order()[0])
        .unwrap();
    let device = ctx.device();
    let queue = ctx.queue();
    assert!(Batch::new(device, &clip, 0).is_err());
    assert!(Batch::new(device, &clip, usize::MAX).is_err());
    let mut batch = Batch::new(device, &clip, 5).unwrap();
    assert!(batch.readback(device, queue).unwrap().is_empty());
    let mut enc = device.create_command_encoder(&Default::default());
    for invalid in [
        &[][..],
        &[f32::NAN],
        &[0.; 6],
        &[-1.],
        &[clip.duration() + 1.],
    ] {
        assert!(batch
            .encode(queue, &mut enc, invalid, Skinning::Compute)
            .is_err());
    }
    for times in [&[0., 0.73, 0.5, 1., 0.13][..], &[0.501], &[0.8, 0.15]] {
        let times: Vec<_> = times.iter().map(|t| t * clip.duration()).collect();
        let mut reference = clip.player();
        for mode in [Skinning::Cpu, Skinning::Compute] {
            let mut enc = device.create_command_encoder(&Default::default());
            let size = batch.encode(queue, &mut enc, &times, mode).unwrap();
            queue.submit([enc.finish()]);
            let positions = batch.readback(device, queue).unwrap();
            assert_eq!(positions.len(), batch.stride() * times.len());
            if mode == Skinning::Cpu {
                assert_eq!(size, positions.len() * 8);
            }
            let parts: Vec<_> = batch.parts().collect();
            for (i, &time) in times.iter().enumerate() {
                let frame = reference.sample(time).unwrap();
                assert_eq!(frame.draws().len(), batch.draws(i).len());
                for (d, cmd) in frame.draws().zip(batch.draws(i)) {
                    let part = &parts[cmd.part];
                    assert_eq!((part.mesh, part.texture), (d.mesh, d.texture));
                    assert_eq!(cmd.appearance, d.appearance);
                    assert_eq!(cmd.dark, d.dark_color);
                    assert_eq!(d.positions.len(), part.vertices.len());
                    let xy = &positions[i * batch.stride()..][part.vertices.clone()];
                    for (a, b) in d.positions.iter().zip(xy) {
                        assert!((a.x - b[0]).abs().max((a.y - b[1]).abs()) < 1e-4);
                    }
                }
            }
        }
    }
}

#[test]
fn metal_or_wgpu_batch_matches_independent_cpu_samples() {
    let ctx = WgpuContext::new().unwrap();
    eprintln!("{} {}", ctx.adapter_name(), ctx.adapter_backend());
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    compare(
        &ctx,
        Model::import_spine(&fixture.join("sequence.json")).unwrap(),
    );
    let root = tempfile::tempdir().unwrap();
    for (file, name) in [("dating.atlas", "mix.atlas"), ("tile.png", "tile.png")] {
        fs::copy(fixture.join(file), root.path().join(name)).unwrap();
    }
    let path = root.path().join("mix.json");
    fs::write(
        &path,
        r#"{
      "skeleton":{"spine":"4.3.26"},
      "bones":[{"name":"root"},{"name":"child","parent":"root","x":2}],
      "slots":[{"name":"layer","bone":"root","attachment":"shape"}],
      "skins":[{"name":"default","attachments":{"layer":{
        "shape":{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],
          "vertices":[2,0,0,0,0.25,1,1,0,0.75,1,0,1,0,1,1,0,0,1,1]},
        "other":{"path":"tile","width":2,"height":2}
      }}}],
      "animations":{"mix":{
        "bones":{"child":{"translatey":[{},{"time":1,"value":7}]}},
        "slots":{"layer":{"attachment":[{"time":0.5,"name":"other"},{"time":1,"name":null}]}}
      }}
    }"#,
    )
    .unwrap();
    compare(&ctx, Model::import_spine(&path).unwrap());
}
