//! Addresses and helpers for FeedingFrenzy.exe (GameHouse build, 2005-07-18, no ASLR).
//! Every address here was found in Ghidra; see docs/reverse-engineering.md.

use std::ffi::c_void;

/// The game's std::string (MSVC 7.1 layout, 28 bytes): a buffer or a pointer at +4.
#[repr(C)]
pub struct Str {
    alloc: u32,
    buf: [u8; 16],
    size: u32,
    res: u32,
}

const _: () = assert!(std::mem::size_of::<Str>() == 28);

impl Str {
    pub fn as_string(&self) -> String {
        let n = self.size as usize;
        let bytes = if self.res < 16 {
            &self.buf[..n.min(16)]
        } else {
            let p = u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as *const u8;
            if p.is_null() {
                return String::new();
            }
            // SAFETY: the game's string points at `size` bytes.
            unsafe { std::slice::from_raw_parts(p, n) }
        };
        saf::latin1(bytes)
    }
}

pub type Obj = *mut c_void;

// Game functions.
type StrAssignFn = unsafe extern "thiscall" fn(*mut Str, *const u8, usize) -> Obj; // 0x403b70
type FreeFn = unsafe extern "C" fn(Obj); // 0x462dad
type AllocFn = unsafe extern "C" fn(usize) -> Obj; // 0x462421
type ScreenCtorFn = unsafe extern "thiscall" fn(Obj, i32) -> Obj; // 0x44b530
type ShowScreenFn = unsafe extern "thiscall" fn(Obj, Obj, f32); // 0x42ba60
type SetListenerFn = unsafe extern "thiscall" fn(Obj, Obj); // 0x44aa80
pub type ActionFn = unsafe extern "thiscall" fn(Obj, Str); // 0x42f190
pub type PresentFn = unsafe extern "thiscall" fn(Obj); // 0x474db0
type StartGameFn = unsafe extern "thiscall" fn(Obj, i32, i32); // 0x42ee90
pub type SetAnimPathFn = unsafe extern "thiscall" fn(Obj, Str); // 0x414af0
pub type SetFilterFn = unsafe extern "thiscall" fn(Obj, Obj); // 0x4070a0
/// A rectangle as the game passes it by value (four floats; scaled by 1.0 at 0x4a5f08).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect4(pub [f32; 4]);
pub type SetRectFn = unsafe extern "thiscall" fn(Obj, Rect4);
pub type SetPtrFn = unsafe extern "thiscall" fn(Obj, *mut u8);
pub type SetIntFn = unsafe extern "thiscall" fn(Obj, i32);
pub type SetTwoIntsFn = unsafe extern "thiscall" fn(Obj, i32, i32);
pub type FilterCtorFn = unsafe extern "thiscall" fn(Obj, i32) -> Obj; // 0x448960

unsafe fn func<T>(addr: usize) -> T {
    // SAFETY: the caller names a function of the game with this signature.
    unsafe { std::mem::transmute_copy(&addr) }
}

pub const APP_PTR: usize = 0x4c0880; // the App object
pub const ACTION_SLOT: usize = 0x4a663c; // vtable slot: App::onAction(std::string)
pub const PRESENT_SLOT: usize = 0x4ab978; // vtable slot: DDrawDisplay::present()
pub const STAGE_ACTION_SLOT: usize = 0x4a5bc4; // vtable slot: StageScreen::onAction(std::string)
const SCREEN_SIZE: usize = 0x154; // size of a plain XML screen object
// The player fish (PlayerFish, vtable 0x4a2910, made by 0x417530 from its config):
pub const PLAYER_ANIM_PATH_SLOT: usize = 0x4a2910 + 0xe8; // setAnimPath(std::string) 0x414af0: loads its art
pub const SET_FILTER_SLOT: usize = 0x1f0;
// Then, after setAnimPath, its body from the config: setHotSpot(rect by value) 0x406e20,
// setCollision(rect object*: vtable, four floats) 0x406290, setEatFinishFrame(int) 0x4070b0,
// setUnsafeEatFrames(int first, int last) 0x4071b0.
pub const PLAYER_HOT_SPOT_SLOT: usize = 0x4a2910 + 0x108;
pub const PLAYER_COLLISION_SLOT: usize = 0x4a2910 + 0x128;
pub const PLAYER_EAT_FINISH_SLOT: usize = 0x4a2910 + 0x1f8;
pub const PLAYER_UNSAFE_EAT_SLOT: usize = 0x4a2910 + 0x218; // setColorFilter(filter*) 0x4070a0, called before setAnimPath
// The colour filter an hsvOffset makes: 0x28 bytes, constructed with 0x448960(obj, 1);
// its first virtual function recolours one pixel: (x?, y?, r, g, b, a, &r, &g, &b, &a).
pub const FILTER_SIZE: usize = 0x28;
pub const FILTER_CTOR: usize = 0x448960;

// App fields.
const APP_STATE: usize = 0x54; // 4 = playing a stage
const APP_STAGE: usize = 0x20; // the stage manager while playing
const APP_SCORE: usize = 0x58; // the score keeper (see 0x4356a0): lives, score, two more ints, then the mode
pub const KEEPER_INTS: usize = 5; // what a saved race keeps of it: lives, score, +8, +0xc (6000 at start), +0x10
pub const KEEPER_MODE: usize = 0x14;
pub const APP_STAGE_INDEX: usize = 0x1e4; // the stage being played, as an index in the stage manifest
// Stage manager fields.
pub const STAGE_PLAYER: usize = 0x128;
pub const STAGE_LAYER: usize = 0x124; // the layer the fish swim in; its +0x2c/+0x30 is the scroll
pub const STAGE_NAME: usize = 0x1ec; // std::string: "Stage 1: Small Fish, Small Pond"
// Fish (and layer) fields.
pub const POS_X: usize = 0x2c;
pub const POS_Y: usize = 0x30;
pub const SCALE_X: usize = 0x3c;
pub const SCALE_Y: usize = 0x40; // scaleX < 0: facing right
// Display fields.
pub const BACK_SURFACE: usize = 0x50; // IDirectDrawSurface*

/// Read a field of a game object.
pub fn field<T: Copy>(obj: Obj, off: usize) -> T {
    // SAFETY: obj is a live game object with a T at `off` (see the offsets above).
    unsafe { ((obj as *const u8).add(off) as *const T).read_unaligned() }
}

pub fn app() -> Obj {
    // SAFETY: a global of the exe.
    unsafe { *(APP_PTR as *const Obj) }
}

/// Make a game string (allocated by the game, so the game may free it).
pub fn make_str(s: &str) -> Str {
    let mut out = Str { alloc: 0, buf: [0; 16], size: 0, res: 15 };
    let b = saf::to_latin1(s);
    // SAFETY: the game's std::string assign.
    unsafe { func::<StrAssignFn>(0x403b70)(&mut out, b.as_ptr(), b.len()) };
    out
}

/// Assign to a game string in place (in a game object).
pub fn assign_str(at: *mut Str, s: &str) {
    let b = saf::to_latin1(s);
    // SAFETY: the game's std::string assign, on a string the game made.
    unsafe { func::<StrAssignFn>(0x403b70)(at, b.as_ptr(), b.len()) };
}

pub fn destroy_str(s: Str) {
    if s.res >= 16 {
        let p = u32::from_le_bytes([s.buf[0], s.buf[1], s.buf[2], s.buf[3]]) as Obj;
        if !p.is_null() {
            // SAFETY: the game allocated it.
            unsafe { func::<FreeFn>(0x462dad)(p) };
        }
    }
}

pub fn alloc(n: usize) -> Obj {
    // SAFETY: the game's operator new.
    unsafe { func::<AllocFn>(0x462421)(n) }
}

pub fn show_screen(screen: Obj, fade: f32) {
    // SAFETY: App::showScreen.
    unsafe { func::<ShowScreenFn>(0x42ba60)(app(), screen, fade) }
}

pub fn hide_screen(screen: Obj, fade: f32) {
    // SAFETY: App::hideScreen.
    unsafe { func::<ShowScreenFn>(0x42baf0)(app(), screen, fade) }
}

/// Start a game (mode 0 normal, 1 time attack) at a stage (index in the stage manifest):
/// resets the score keeper, sets the mode and loads the stage start screen.
pub fn start_game(mode: i32, stage: i32) {
    // SAFETY: App::startGame.
    unsafe { func::<StartGameFn>(0x42ee90)(app(), mode, stage) }
}

pub fn filter_ctor() -> FilterCtorFn {
    // SAFETY: the colour filter's constructor.
    unsafe { func(FILTER_CTOR) }
}

/// The App's state: 0 starting up, 1 in the menus, 2 while a stage loads, 4 once its start
/// screen is up and while playing (-1 before the App exists).
pub fn state() -> i32 {
    let a = app();
    if a.is_null() { -1 } else { field(a, APP_STATE) }
}

/// The current stage manager, or null when not playing.
pub fn stage() -> Obj {
    let a = app();
    if a.is_null() {
        return std::ptr::null_mut();
    }
    let state: i32 = field(a, APP_STATE);
    if state != 4 && state < 0xb {
        return std::ptr::null_mut();
    }
    field(a, APP_STAGE)
}

pub fn player() -> Obj {
    let st = stage();
    if st.is_null() { st } else { field(st, STAGE_PLAYER) }
}

pub fn stage_name() -> String {
    let st = stage();
    if st.is_null() {
        return String::new();
    }
    // SAFETY: the stage manager's name string.
    unsafe { (*((st as *const u8).add(STAGE_NAME) as *const Str)).as_string() }
}

pub fn keeper() -> *mut i32 {
    let a = app();
    if a.is_null() { std::ptr::null_mut() } else { field(a, APP_SCORE) }
}

pub fn score() -> i32 {
    let k = keeper();
    if k.is_null() { 0 } else { field(k as Obj, 4) }
}

/// Load an XML screen the way the game loads its own (see App::init at 0x42e509).
pub fn load_screen(xml_path: &str) -> Obj {
    // SAFETY: the same steps as App::init: allocate, construct, run the virtual base's
    // init, load the XML, and make the App listen to its buttons.
    unsafe {
        let obj = alloc(SCREEN_SIZE);
        if obj.is_null() {
            return obj;
        }
        let obj = func::<ScreenCtorFn>(0x44b530)(obj, 1);
        let o = obj as *mut u8;
        let vbtable = *(o.add(4) as *const *const i32);
        let vbase = o.add(4).offset(*vbtable.add(1) as isize) as Obj;
        let init: unsafe extern "thiscall" fn(Obj) = **(vbase as *const *const unsafe extern "thiscall" fn(Obj));
        init(vbase);
        let load: unsafe extern "thiscall" fn(Obj, Str) = *(*(obj as *const *const usize)).add(0xf0 / 4).cast();
        load(obj, make_str(xml_path)); // the game frees the string
        func::<SetListenerFn>(0x44aa80)(obj, (app() as *mut u8).add(0xc) as Obj);
        obj
    }
}

/// Overwrite the exe's code at `at` with `new`, if it still holds `old`.
pub fn patch_code(at: usize, old: &[u8], new: &[u8]) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    // SAFETY: at is code in the exe, checked against the bytes expected there.
    unsafe {
        if std::slice::from_raw_parts(at as *const u8, old.len()) != old {
            return false;
        }
        let mut prot = 0;
        VirtualProtect(at as *const c_void, new.len(), PAGE_EXECUTE_READWRITE, &mut prot);
        std::ptr::copy_nonoverlapping(new.as_ptr(), at as *mut u8, new.len());
        VirtualProtect(at as *const c_void, new.len(), prot, &mut prot);
        true
    }
}

/// The game's message loop (0x46d300) asks PeekMessage (no remove) whether a message waits,
/// then takes it with GetMessage. Through cnc-ddraw's hooks the message Peek saw is sometimes
/// gone by then, and GetMessage waits for the next: in a window in the background, with no
/// input, that never comes and the game stays black as it starts up. This takes the message
/// with Peek (remove) instead, and hands back an empty one when there is none.
unsafe extern "system" fn get_message(
    msg: *mut windows_sys::Win32::UI::WindowsAndMessaging::MSG,
    hwnd: windows_sys::Win32::Foundation::HWND,
    min: u32,
    max: u32,
) -> windows_sys::Win32::Foundation::BOOL {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PM_REMOVE, WM_QUIT};
    type PeekFn = unsafe extern "system" fn(
        *mut windows_sys::Win32::UI::WindowsAndMessaging::MSG,
        windows_sys::Win32::Foundation::HWND,
        u32,
        u32,
        u32,
    ) -> windows_sys::Win32::Foundation::BOOL;
    // SAFETY: 0x49e208 is the exe's PeekMessageA import (cnc-ddraw's hook, once it is in).
    unsafe {
        let peek: PeekFn = std::mem::transmute(*(PEEK_MESSAGE_IMPORT as *const usize));
        if peek(msg, hwnd, min, max, PM_REMOVE) != 0 {
            return ((*msg).message != WM_QUIT) as i32;
        }
        std::ptr::write_bytes(msg, 0, 1); // WM_NULL to no window: dispatching it does nothing
        1
    }
}

const PEEK_MESSAGE_IMPORT: usize = 0x49e208;

/// Point the message loop's GetMessage at `get_message`: `mov edi, [GetMessageA]` becomes
/// `mov edi, get_message`.
pub fn fix_message_loop() -> bool {
    let mut new = vec![0xbf];
    new.extend_from_slice(&(get_message as *const () as u32).to_le_bytes());
    new.push(0x90);
    patch_code(0x46d2e4, &[0x8b, 0x3d, 0x10, 0xe2, 0x49, 0x00], &new)
}

/// Replace a vtable slot; returns what was there.
pub fn swap_slot(slot: usize, f: usize) -> usize {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    // SAFETY: slot is a vtable entry of the exe; it is made writable for the swap.
    unsafe {
        let mut old = 0;
        VirtualProtect(slot as *const c_void, 4, PAGE_READWRITE, &mut old);
        let prev = *(slot as *const usize);
        *(slot as *mut usize) = f;
        VirtualProtect(slot as *const c_void, 4, old, &mut old);
        prev
    }
}

/// The function in an object's vtable at byte offset `off`.
pub fn virtual_fn(obj: Obj, off: usize) -> usize {
    // SAFETY: obj is a live game object.
    unsafe { *(*(obj as *const *const usize)).add(off / 4) }
}
