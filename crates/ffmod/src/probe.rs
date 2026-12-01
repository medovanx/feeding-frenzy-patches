//! Looking around the running game's memory (FFMOD_DUMP=1): a development aid for finding
//! where the game keeps things. Reads only, and only memory that is there.

use crate::{game, log};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
};

pub fn readable(p: usize, len: usize) -> bool {
    if !(0x10000..=0x7fff_0000).contains(&p) {
        return false;
    }
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: VirtualQuery only describes memory.
    let n = unsafe { VirtualQuery(p as *const _, &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
    if n == 0 || mbi.State != MEM_COMMIT || mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || mbi.Protect == 0 {
        return false;
    }
    p + len <= mbi.BaseAddress as usize + mbi.RegionSize
}

pub fn u32_at(p: usize) -> Option<u32> {
    readable(p, 4).then(|| unsafe { (p as *const u32).read_unaligned() })
}

fn f32_at(p: usize) -> f32 {
    u32_at(p).map(f32::from_bits).unwrap_or(f32::NAN)
}

/// An object's vtable, when it looks like one (inside the exe's read-only data).
fn vtable_of(obj: usize) -> Option<u32> {
    u32_at(obj).filter(|v| (0x49e000..0x4c0000).contains(v))
}

fn describe(obj: usize) -> String {
    match vtable_of(obj) {
        Some(vt) => format!(
            "obj vt={vt:#x} pos=({:.0},{:.0}) scale=({:.2},{:.2})",
            f32_at(obj + 0x2c),
            f32_at(obj + 0x30),
            f32_at(obj + 0x3c),
            f32_at(obj + 0x40)
        ),
        None => String::new(),
    }
}

/// Every field of an object: values, objects it points to, and vectors (begin, end, capacity
/// of pointers) with what is in them.
pub fn dump(name: &str, base: usize, size: usize) {
    log!("== probe {name} at {base:#x}");
    let mut off = 0;
    while off < size {
        let Some(v) = u32_at(base + off) else { break };
        let v = v as usize;
        let mut line = format!("  +{off:#05x} = {v:#010x}");
        let d = describe(v);
        if !d.is_empty() {
            line += &format!("  -> {d}");
        }
        // A vector: three pointers, begin <= end <= capacity, a few dozen entries at most.
        if let (Some(e), Some(c)) = (u32_at(base + off + 4), u32_at(base + off + 8)) {
            let (e, c) = (e as usize, c as usize);
            if v != 0
                && v <= e
                && e <= c
                && (e - v).is_multiple_of(4)
                && (e - v) / 4 <= 400
                && e > v
                && readable(v, e - v)
            {
                let n = (e - v) / 4;
                let objs: Vec<String> =
                    (0..n.min(6)).filter_map(|i| u32_at(v + i * 4)).map(|p| describe(p as usize)).collect();
                line += &format!("  VECTOR[{n}] {}", objs.join(" | "));
            }
        }
        log!("{line}");
        off += 4;
    }
}

pub fn dump_stage() {
    let stage = game::stage() as usize;
    if stage == 0 {
        return;
    }
    dump("stage manager", stage, 0x300);
    let (b, e) = (game::field::<usize>(stage as game::Obj, 0x194), game::field::<usize>(stage as game::Obj, 0x198));
    let fish: Vec<usize> = (b..e).step_by(4).filter_map(u32_at).map(|v| v as usize).collect();
    for (i, f) in fish.iter().enumerate().take(4) {
        dump(&format!("fish {i}"), *f, 0x2c0);
    }
    let (b, e) = (game::field::<usize>(stage as game::Obj, 0x2a0), game::field::<usize>(stage as game::Obj, 0x2a4));
    for (i, p) in (b..e).step_by(4).enumerate() {
        if let Some(s) = u32_at(p) {
            dump(&format!("spawner {i}"), s as usize, 0x1f0);
        }
    }
}
