//! Standalone benchmark, compiled by multi.py outside the runtime crate.
//! Workers own disjoint groups. Imports, setup and parity checks are untimed.
use std::{
    ffi::{c_char, c_void, CString},
    hint::black_box,
    marker::PhantomData,
    path::Path,
    ptr::NonNull,
    sync::Barrier,
    thread,
    time::Instant,
};
use zipzi_rust::{CompiledModel, GameModel, Instance, Model, MotionHandle, Vec2};

const DT: f32 = 1. / 60.;
const WARMUP: usize = 12;

unsafe extern "C" {
    fn multi_source(
        json: *const c_char,
        atlas: *const c_char,
        motion: *const c_char,
        duration: f32,
    ) -> *mut c_void;
    fn multi_drop_source(ptr: *mut c_void);
    fn multi_group(source: *mut c_void, mode: i32, phases: *const f32, n: usize) -> *mut c_void;
    fn multi_drop_group(ptr: *mut c_void);
    fn multi_step(ptr: *mut c_void);
    fn multi_copy(ptr: *mut c_void, actor: usize, out: *mut f32, count: usize) -> bool;
}

struct Source(NonNull<c_void>);
impl Source {
    fn new(json: &str, atlas: &str, motion: &str, duration: f32) -> Self {
        let strings = [json, atlas, motion].map(|s| CString::new(s).unwrap());
        let [j, a, m] = strings.each_ref().map(|s| s.as_ptr());
        // SAFETY: C++ consumes these names synchronously and owns the loaded data.
        Self(NonNull::new(unsafe { multi_source(j, a, m, duration) }).expect("duration mismatch"))
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: only the owner destroys this allocation, after all Groups.
        unsafe { multi_drop_source(self.0.as_ptr()) };
    }
}

struct Group<'a>(NonNull<c_void>, PhantomData<&'a Source>);
// SAFETY: each group owns its mutable skeletons, state and renderers. These
// clips only share immutable animation, skeleton and atlas data. Groups are
// created and destroyed serially. A worker borrows its group exclusively.
unsafe impl Send for Group<'_> {}
impl<'a> Group<'a> {
    fn new(source: &'a Source, mode: &str, phases: &[f32]) -> Self {
        let mode = match mode {
            "commands" => 0,
            "xy" => 1,
            "direct" => 2,
            _ => panic!("unknown mode"),
        };
        // SAFETY: phases is valid for the call. Source outlives this group.
        let ptr = unsafe { multi_group(source.0.as_ptr(), mode, phases.as_ptr(), phases.len()) };
        Self(NonNull::new(ptr).unwrap(), PhantomData)
    }
    fn positions(&mut self, i: usize, dst: &mut [[f32; 2]]) {
        let out = dst.as_flattened_mut();
        // SAFETY: multi_copy checks the actor index and available float count.
        assert!(
            unsafe { multi_copy(self.0.as_ptr(), i, out.as_mut_ptr(), out.len()) },
            "vertex count"
        );
    }
}
impl Drop for Group<'_> {
    fn drop(&mut self) {
        // SAFETY: the owning group is only dropped once, after worker joins.
        unsafe { multi_drop_group(self.0.as_ptr()) };
    }
}

struct Actor {
    player: Instance,
    clock: f32,
}

enum Work<'a> {
    Rust(Vec<Actor>),
    Spine(Group<'a>),
}

impl Work<'_> {
    fn step(&mut self) {
        match self {
            Self::Rust(actors) => {
                for a in actors {
                    // Match Spine's unwrapped f32 track clock and loop modulo.
                    a.clock += DT;
                    let time = a.clock % a.player.plan().duration();
                    black_box(a.player.sample(time).unwrap());
                }
            }
            // SAFETY: one exclusive group per worker, all data live until join.
            Self::Spine(g) => unsafe { multi_step(g.0.as_ptr()) },
        }
    }
}

fn measure(groups: &mut [Work<'_>], frames: usize) -> Vec<u128> {
    let mut ns = Vec::with_capacity(frames);
    let sync = Barrier::new(groups.len());
    let parallel = groups.len() > 1;
    let (caller, others) = groups.split_first_mut().unwrap();
    thread::scope(|scope| {
        for other in others {
            let sync = &sync;
            scope.spawn(move || {
                for _ in 0..WARMUP + frames {
                    sync.wait();
                    other.step();
                    sync.wait();
                }
            });
        }
        for k in 0..WARMUP + frames {
            let start = Instant::now();
            if parallel {
                sync.wait();
            }
            caller.step();
            if parallel {
                sync.wait();
            }
            let elapsed = start.elapsed();
            if k >= WARMUP {
                ns.push(elapsed.as_nanos());
            }
        }
    });
    ns
}

// Match once per occurrence, independent of attachment order or draw batching.
fn vertex_error(expected: &[Vec2], got: &mut [[f32; 2]]) -> f32 {
    let mut sorted = expected.to_vec();
    sorted.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    assert!(got.iter().flatten().all(|v| v.is_finite()));
    got.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    let mut error = 0_f32;
    for point in sorted {
        let start = got.partition_point(|p| p[0] < point.x - 0.05);
        let mut best = (f32::INFINITY, 0);
        for (i, [x, y]) in got[start..].iter().enumerate() {
            if *x > point.x + 0.05 {
                break;
            }
            let d = (point.x - x).hypot(point.y - y);
            if d < best.0 {
                best = (d, start + i);
            }
        }
        assert!(
            best.0 <= 0.05,
            "unmatched vertex {point:?} at distance {}",
            best.0
        );
        got[best.1][1] = f32::INFINITY;
        error = error.max(best.0);
    }
    error
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(
        args.len(),
        10,
        "JSON ATLAS MOTION COUNT WORKERS FRAMES MODES WORKSPACE OFFSET"
    );
    let [count, workers, frames] = [4, 5, 6].map(|i| args[i].parse::<usize>().unwrap());
    assert!((1..=count).contains(&workers) && frames > 0);
    let native = args[2] == "-";
    let model = if native {
        Model::open(Path::new(&args[1]), Path::new(&args[8]))?
    } else {
        Model::import_spine(Path::new(&args[1]))?
    };
    let doc = model.document();
    let motion = if native {
        doc.motion_order().first().and_then(|id| doc.motion(id))
    } else {
        doc.skeletal_motion_by_name(&args[3])
    }
    .ok_or("no motion")?;
    let clip = GameModel::from_bytes(&model.bake(&Default::default())?.bytes)?.model;
    let handle = clip.motion_by_name(&motion.name)?;
    let duration = clip.plan(handle)?.duration();
    assert!(duration > 0.);
    let source = (!native).then(|| Source::new(&args[1], &args[2], &args[3], duration));
    let offset = args[9].parse::<f32>()?;
    assert!((0.0..1.).contains(&offset));
    let phases: Vec<_> = (0..count)
        .map(|i| (i as f32 + offset) / count as f32 * duration)
        .collect();
    let split = |w: usize| &phases[w * count / workers..(w + 1) * count / workers];
    for mode in args[7].split(',') {
        let mut groups: Vec<_> = (0..workers)
            .map(|w| {
                if mode == "rust" {
                    Work::Rust(
                        split(w)
                            .iter()
                            .map(|&clock| {
                                let mut player = clip.instance();
                                player.select(handle).unwrap();
                                black_box(player.sample(clock).unwrap());
                                Actor { player, clock }
                            })
                            .collect(),
                    )
                } else {
                    Work::Spine(Group::new(source.as_ref().unwrap(), mode, split(w)))
                }
            })
            .collect();
        let ns = measure(&mut groups, frames);
        let (vertices, error) = verify(&clip, handle, &mut groups, &phases, frames);
        println!("{mode} {vertices} {error} {ns:?}");
    }
    Ok(())
}

// Reconstruct each independent clock and verify the final frame out of band.
fn verify(
    clip: &CompiledModel,
    handle: MotionHandle,
    groups: &mut [Work<'_>],
    phases: &[f32],
    frames: usize,
) -> (usize, f32) {
    let workers = groups.len();
    let mut reference = clip.instance();
    reference.select(handle).unwrap();
    let mut xy = Vec::new();
    let mut vertices = 0;
    let mut worst = 0_f32;
    for (w, group) in groups.iter_mut().enumerate() {
        let range = w * phases.len() / workers..(w + 1) * phases.len() / workers;
        for (i, &phase) in phases[range].iter().enumerate() {
            let mut t = phase;
            for _ in 0..WARMUP + frames {
                t += DT;
            }
            let time = t % reference.plan().duration();
            let frame = reference.sample(time).unwrap();
            vertices += frame.positions().len();
            match group {
                Work::Spine(g) => {
                    xy.resize(frame.positions().len(), [0.; 2]);
                    g.positions(i, &mut xy);
                    worst = worst.max(vertex_error(frame.positions(), &mut xy));
                }
                Work::Rust(actors) => {
                    let actor = &mut actors[i];
                    assert_eq!(actor.player.time(), time);
                    assert_eq!(actor.player.worlds(), reference.worlds());
                }
            }
        }
    }
    (vertices, worst)
}
