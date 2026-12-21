//! Minimal CPU embedding example. All calls on a handle run on its owner thread.
//! Storage handles let C and WASM use the same interface without passing
//! untrusted addresses to the decoder. No Rust object layout crosses the ABI.
use std::{cell::RefCell, collections::HashMap, panic::catch_unwind};
use zipzi_rust::{GameModel, Instance};

const BAD_HANDLE: i32 = -1;
const LIMIT: i32 = -2;
const INVALID: i32 = -3;
const PANIC: i32 = -4;
const BUDGET: usize = 64 << 20;

enum Object {
    Bytes(Vec<u8>),
    Model(GameModel),
    Actor(Box<Instance>),
}
#[derive(Default)]
struct Store {
    objects: HashMap<i32, Object>,
    bytes: usize,
}
thread_local! {static STORE:RefCell<Store>=RefCell::new(Store::default());}
impl Store {
    fn add(&mut self, obj: Object) -> Result<i32, i32> {
        if self.objects.len() >= 4096 {
            return Err(LIMIT);
        }
        // Never let a handle from another thread alias one of our own objects.
        use std::sync::atomic::{AtomicI32, Ordering};
        static NEXT: AtomicI32 = AtomicI32::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| LIMIT)?;
        if let Object::Bytes(data) = &obj {
            self.bytes += data.len();
        }
        self.objects.insert(id, obj);
        Ok(id)
    }
    fn actor(&mut self, id: i32) -> Result<&mut Instance, i32> {
        match self.objects.get_mut(&id) {
            Some(Object::Actor(a)) => Ok(a),
            _ => Err(BAD_HANDLE),
        }
    }
}
fn run(f: impl FnOnce(&mut Store) -> Result<i32, i32> + std::panic::UnwindSafe) -> i32 {
    catch_unwind(|| STORE.with(|s| f(&mut s.borrow_mut())))
        .unwrap_or(Err(PANIC))
        .unwrap_or_else(|code| code)
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_bytes(len: u32) -> i32 {
    run(|s| {
        if len == 0 || len as usize > BUDGET - s.bytes {
            return Err(LIMIT);
        }
        s.add(Object::Bytes(vec![0; len as usize]))
    })
}
/// Reacquire after WASM memory growth. Valid until this buffer is released.
#[unsafe(no_mangle)]
pub extern "C" fn zz_data(id: i32) -> *mut u8 {
    catch_unwind(|| {
        STORE.with(|s| match s.borrow_mut().objects.get_mut(&id) {
            Some(Object::Bytes(b)) => b.as_mut_ptr(),
            _ => std::ptr::null_mut(),
        })
    })
    .unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_load(id: i32) -> i32 {
    run(|s| {
        let Some(Object::Bytes(b)) = s.objects.get(&id) else {
            return Err(BAD_HANDLE);
        };
        let game = GameModel::from_bytes(b).map_err(|_| INVALID)?;
        s.add(Object::Model(game))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_actor(model: i32) -> i32 {
    run(|s| {
        let Some(Object::Model(m)) = s.objects.get(&model) else {
            return Err(BAD_HANDLE);
        };
        s.add(Object::Actor(Box::new(m.model.instance())))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_select(actor: i32, index: u32) -> i32 {
    run(|s| {
        let a = s.actor(actor)?;
        let handle = a.model().motions().nth(index as usize).ok_or(INVALID)?.0;
        a.select(handle).map_err(|_| INVALID)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_advance_to(actor: i32, time: f64) -> i32 {
    run(|s| {
        let frame = s.actor(actor)?.advance_to(time).map_err(|_| INVALID)?;
        frame
            .positions()
            .len()
            .checked_mul(8)
            .and_then(|n| n.try_into().ok())
            .ok_or(LIMIT)
    })
}
/// Copy pairs of little-endian float32 coordinates. Preflight before writing.
#[unsafe(no_mangle)]
pub extern "C" fn zz_copy_xy(actor: i32, out: i32) -> i32 {
    run(|s| {
        if actor == out {
            return Err(BAD_HANDLE);
        }
        let [Some(Object::Actor(a)), Some(Object::Bytes(b))] =
            s.objects.get_disjoint_mut([&actor, &out])
        else {
            return Err(BAD_HANDLE);
        };
        let points = a.frame().positions();
        let bytes = points.len().checked_mul(8).ok_or(LIMIT)?;
        if bytes > b.len() {
            return Err(LIMIT);
        }
        for (dst, p) in b.chunks_exact_mut(8).zip(points) {
            dst[..4].copy_from_slice(&p.x.to_le_bytes());
            dst[4..].copy_from_slice(&p.y.to_le_bytes());
        }
        Ok(bytes as i32)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_drop(id: i32) -> i32 {
    run(|s| {
        if let Object::Bytes(b) = s.objects.remove(&id).ok_or(BAD_HANDLE)? {
            s.bytes -= b.len();
        }
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn zz_error(code: i32) -> *const std::ffi::c_char {
    match code {
        BAD_HANDLE => c"invalid handle",
        LIMIT => c"capacity exceeded",
        INVALID => c"invalid input",
        PANIC => c"internal failure",
        _ => c"ok",
    }
    .as_ptr()
}
