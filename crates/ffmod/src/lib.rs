//! ffmod.dll: online play for Feeding Frenzy.
//!
//! FeedingFrenzy.exe (patched by ffpatch) loads this DLL before it starts. The DLL hooks
//! four virtual functions by replacing their vtable slots (and wraps the window's
//! procedure to catch the keys while a name is typed):
//!
//! - `App::onAction(std::string)`: menu buttons; adds the "online*" actions (rooms,
//!   lobby, name and colour) and starts everyone in a room together
//! - `StageScreen::onAction`: Continue on a stage start screen starts everyone waiting there
//! - `PlayerFish::setAnimPath`: in a room, your fish's art is loaded in your fish colour
//! - `DDrawDisplay::present()`: every frame; runs the room and draws the other players'
//!   fish and the standings over the picture just before it is shown
//!
//! Everything here runs on the game's one thread, except the network threads (net.rs) and
//! the sprite loaders (sprites.rs), which keep their own state behind locks.

#![allow(clippy::missing_safety_doc)]

mod archive;
mod autopilot;
mod bites;
mod body;
mod chat;
mod game;
mod log;
mod net;
mod pause;
mod probe;
mod race;
mod screens;
mod sea;
mod sprites;

use autopilot::*;
use bites::*;
use body::*;
use chat::*;
use game::{Obj, Str, field};
use pause::*;
use race::*;
use screens::*;
use sprites::{Color, rgb};
use std::cell::UnsafeCell;
use std::collections::BTreeMap;
use std::ffi::{CString, c_void};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::WindowsProgramming::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---- state ----------------------------------------------------------------------------

/// Fish colours, as on the Online screen (crates/ffpatch online.rs COLORS): 0 is the fish
/// as the game draws it, the others tint it. Saved in ffmod.ini, [online] color=.
const COLORS: [Color; 9] = [
    0,
    rgb(235, 64, 52),
    rgb(255, 150, 40),
    rgb(250, 222, 60),
    rgb(90, 210, 80),
    rgb(40, 205, 200),
    rgb(60, 125, 255),
    rgb(165, 95, 240),
    rgb(255, 110, 190),
];
const COLOR_NAMES: [&str; 9] = ["As drawn", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"];

const GOLD: Color = rgb(255, 236, 140);
const WHITE: Color = rgb(255, 255, 255);
const GREEN: Color = rgb(190, 255, 190);
const AMBER: Color = rgb(255, 225, 170);
const INFO_FONT: &str = "resources/menus/infoText14.xml";
const HUD_FONT: &str = "resources/hud/textFont.xml";
const NAME_MAX: usize = 16;

/// Each player's game keeps where they got to in their last online race (ffmod.ini,
/// [race]): the stage and the score keeper as that stage began. The host's Saved Race
/// starts everyone at the host's saved stage, each with their own saved score and lives.
#[derive(Clone, Default)]
struct SavedRace {
    ok: bool,
    mode: i32,
    stage: i32,
    keeper: [i32; game::KEEPER_INTS],
    stage_name: String,
}

/// How one other player's fish is being drawn: where it was last drawn, and when it last
/// turned or ate (to play those animations).
#[derive(Default)]
struct Ghost {
    last_sx: f32,
    last_score: i32,
    turn_at: u32,
    eat_at: u32,
    dx: f32,
    dy: f32,
    placed: bool,
    logged: bool,
    last_log: u32,
}

struct Mod {
    dir: PathBuf,
    ini: CString,
    name: String,
    color: i32,
    host_address: String,
    auto: String, // FFMOD_AUTO: drive the menus by itself (for the tests)
    auto_players: usize,
    auto_start: String,
    orig_action: usize,
    orig_stage_action: usize,
    orig_present: usize,
    orig_set_anim_path: usize,
    orig_set_hot_spot: usize,
    orig_set_collision: usize,
    orig_set_eat_finish: usize,
    orig_set_unsafe_eat: usize,
    species: i32,
    body_fish: Obj, // the player fish being built with another species' body
    body: Body,
    sea: sea::Sea,
    bitten: BTreeMap<i32, u32>, // when each player was last bitten by us
    chat: Vec<ChatLine>,
    chat_typing: bool,
    chat_draft: String,
    hwnd: isize, // this game's window
    say_at: u32,
    last_state: i32,
    host_paused: bool,
    late_at: u32,
    dropped: bool,
    tried_resume: bool,
    drop_from: u32,
    rejoin: Option<(net::Room, u32, u32)>, // the new host's room, when last tried, tries
    in_race: Vec<i32>,                     // the host's side: players who are in the race (or were sent to it)
    waiting_logged: String,
    was_paused: bool,
    pause_test_at: u32,
    pause_test_done: u32,
    pause_sent: bool,
    pause_sent_at: u32,
    pause_pressed_at: u32,
    said: bool,
    orig_wnd_proc: isize,
    wnd_unicode: bool,
    running_remote: bool, // an action another player asked for is being run
    first_frame: u32,
    /// fftest's stand-in mouse (client point) and when it last came; GetCursorPos's import.
    fake_mouse: (i32, i32),
    fake_mouse_at: u32,
    orig_get_cursor: usize,
    last_send: u32,
    toast: String,
    toast_until: u32,
    playing: bool, // the local stage is running (the fish has moved)
    save: SavedRace,
    screens: [Obj; 8],
    shown: Screen,
    rooms_shown: Vec<net::Room>,
    ready: bool,
    editing: bool,
    draft: String,
    ghosts: BTreeMap<i32, Ghost>,
    follow_stage: String,
    follow_since: u32,
    follow_seen: u32,
    // WatchStage
    last_x: f32,
    last_y: f32,
    at_start: SavedRace,
    scores_since: u32,
    // AutoPilot
    step: i32,
    step_at: u32,
    typing: String,
    rooms_logged: usize,
    preview_logged: i32, // the colour last logged
}

struct Global(UnsafeCell<Option<Mod>>);
// SAFETY: Mod is only touched from the game's thread (and DllMain before it starts).
unsafe impl Sync for Global {}
static STATE: Global = Global(UnsafeCell::new(None));

/// The mod's state. Only from the game's thread; never keep the reference across a call
/// into the game (it may call back into the hooks).
#[allow(clippy::mut_from_ref)]
fn st() -> &'static mut Mod {
    // SAFETY: see Global.
    unsafe { (*STATE.0.get()).as_mut().expect("ffmod state") }
}

fn now() -> u32 {
    unsafe { GetTickCount() }
}

fn toast(s: &str) {
    st().toast = s.to_string();
    st().toast_until = now() + 3000;
}

// ---- ffmod.ini ------------------------------------------------------------------------

fn ini_get(section: &str, key: &str, def: &str) -> String {
    let (s, k, d) = (CString::new(section).unwrap(), CString::new(key).unwrap(), CString::new(def).unwrap());
    let mut buf = [0u8; 256];
    // SAFETY: plain Win32 call with our buffers.
    let n = unsafe {
        windows_sys::Win32::System::WindowsProgramming::GetPrivateProfileStringA(
            s.as_ptr() as _,
            k.as_ptr() as _,
            d.as_ptr() as _,
            buf.as_mut_ptr(),
            buf.len() as u32,
            st().ini.as_ptr() as _,
        )
    };
    saf::latin1(&buf[..n as usize])
}

fn ini_int(section: &str, key: &str, def: i32) -> i32 {
    ini_get(section, key, &def.to_string()).trim().parse().unwrap_or(def)
}

fn ini_put(section: &str, key: &str, value: &str) {
    let (s, k) = (CString::new(section).unwrap(), CString::new(key).unwrap());
    let v = CString::new(saf::to_latin1(value)).unwrap_or_default();
    // SAFETY: plain Win32 call.
    unsafe {
        windows_sys::Win32::System::WindowsProgramming::WritePrivateProfileStringA(
            s.as_ptr() as _,
            k.as_ptr() as _,
            v.as_ptr() as _,
            st().ini.as_ptr() as _,
        )
    };
}

const KEEPER_KEYS: [&str; game::KEEPER_INTS] = ["lives", "score", "keeper2", "keeper3", "keeper4"];

fn load_save() -> SavedRace {
    let mut s =
        SavedRace { stage: ini_int("race", "stage", -1), mode: ini_int("race", "mode", 0), ..Default::default() };
    for (i, k) in KEEPER_KEYS.iter().enumerate() {
        s.keeper[i] = ini_int("race", k, 0);
    }
    s.stage_name = ini_get("race", "stageName", "");
    s.ok = s.stage >= 0 && (s.mode == 0 || s.mode == 1) && s.keeper[0] > 0;
    s
}

fn write_save(s: &SavedRace) {
    ini_put("race", "stage", &s.stage.to_string());
    ini_put("race", "mode", &s.mode.to_string());
    for (i, k) in KEEPER_KEYS.iter().enumerate() {
        ini_put("race", k, &s.keeper[i].to_string());
    }
    ini_put("race", "stageName", &s.stage_name);
    st().save = SavedRace { ok: true, ..s.clone() };
}

// ---- name and fish colour -------------------------------------------------------------

/// A player's name is written in their fish colour (lightened to stay readable).
fn name_color(color: i32) -> Color {
    if color <= 0 || color >= COLORS.len() as i32 {
        return GOLD;
    }
    let c = COLORS[color as usize];
    let up = |v: u8| (v as u32 + (255 - v as u32) * 45 / 100) as u8;
    rgb(up(sprites::red(c)), up(sprites::green(c)), up(sprites::blue(c)))
}

/// Typing a name: a click on the name box starts it; Enter, or any button, keeps it; Esc
/// drops it. The game's window procedure is wrapped to catch the keys meanwhile.
fn finish_editing(keep: bool) {
    if !st().editing {
        return;
    }
    st().editing = false;
    let n = st().draft.trim().to_string();
    if keep && !n.is_empty() && n != st().name {
        st().name = n.clone();
        ini_put("online", "name", &n);
        log!("name: {n}");
        send_profile();
    }
}

/// In a room, the others get a new name, colour or species at once.
fn send_profile() {
    net::set_profile(&st().name, st().color, st().species);
}

fn type_char(c: u32) {
    let draft = &mut st().draft;
    match c {
        8 => {
            draft.pop();
        }
        13 => finish_editing(true),
        27 => finish_editing(false),
        32..127 if c != '|' as u32 && draft.len() < NAME_MAX && !(c == 32 && draft.is_empty()) => {
            draft.push(c as u8 as char)
        }
        _ => {}
    }
}

// ---- chat -----------------------------------------------------------------------------

unsafe extern "system" fn key_proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == FAKE_MOUSE_MSG && !st().auto.is_empty() {
        st().fake_mouse = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
        st().fake_mouse_at = now();
        return 0;
    }
    if st().chat_typing {
        if m == WM_CHAR {
            chat_key(wp as u32);
            return 0;
        }
        if m == WM_KEYDOWN || m == WM_KEYUP {
            return 0; // the game does not see keys meant for the message
        }
    } else if !st().editing && net::connected() && m == WM_CHAR && (wp == 't' as usize || wp == 'T' as usize) {
        st().chat_typing = true;
        st().chat_draft.clear();
        return 0;
    }
    if st().editing {
        if m == WM_CHAR {
            type_char(wp as u32);
            return 0;
        }
        if m == WM_KEYDOWN || m == WM_KEYUP {
            return 0; // the game does not see keys meant for the name
        }
    }
    // SAFETY: the window's own procedure.
    unsafe {
        let orig = std::mem::transmute::<isize, WNDPROC>(st().orig_wnd_proc);
        if st().wnd_unicode { CallWindowProcW(orig, w, m, wp, lp) } else { CallWindowProcA(orig, w, m, wp, lp) }
    }
}

fn wrap_window() {
    if st().orig_wnd_proc != 0 {
        return;
    }
    unsafe extern "system" fn first_window(w: HWND, p: LPARAM) -> BOOL {
        // SAFETY: plain Win32 calls.
        unsafe {
            if GetParent(w).is_null() && IsWindowVisible(w) != 0 {
                *(p as *mut HWND) = w;
                return 0;
            }
        }
        1
    }
    let mut found: HWND = std::ptr::null_mut();
    // SAFETY: plain Win32 calls; the window belongs to this thread.
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(first_window), &mut found as *mut _ as LPARAM);
        st().hwnd = found as isize;
        if found.is_null() {
            return;
        }
        let proc_ = key_proc as *const () as usize as i32;
        st().wnd_unicode = IsWindowUnicode(found) != 0;
        st().orig_wnd_proc = if st().wnd_unicode {
            SetWindowLongW(found, GWL_WNDPROC, proc_)
        } else {
            SetWindowLongA(found, GWL_WNDPROC, proc_)
        } as isize;
    }
    log!("keyboard: window wrapped");
}

fn set_species(s: i32) {
    let s = s.rem_euclid(SPECIES.len() as i32);
    st().species = s;
    ini_put("online", "species", &s.to_string());
    log!("species: {s} ({})", SPECIES[s as usize].0);
    send_profile();
}

fn set_color(c: i32) {
    if !(0..COLORS.len() as i32).contains(&c) {
        return;
    }
    st().color = c;
    ini_put("online", "color", &c.to_string());
    log!("color: {c} ({})", COLOR_NAMES[c as usize]);
    send_profile();
}

// ---- online screens -------------------------------------------------------------------

// ---- drawing --------------------------------------------------------------------------

fn format_score(v: i32) -> String {
    let s = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

#[allow(clippy::too_many_arguments)]
/// Text in one of the game's own fonts. align: 0 left, 1 centre, 2 right.
fn text(dc: HDC, font: &str, mut x: i32, y: i32, s: &str, tint: Color, align: i32, alpha: u8) {
    let Some(f) = sprites::font(font) else { return };
    let w = sprites::text_width(f, s);
    if align == 1 {
        x -= w / 2;
    }
    if align == 2 {
        x -= w;
    }
    sprites::draw_string(dc, f, x, y, s, tint, alpha);
}

fn draw_overlay(display: Obj) {
    let surf: Obj = field(display, game::BACK_SURFACE);
    if surf.is_null() {
        return;
    }
    type GetDcFn = unsafe extern "system" fn(Obj, *mut HDC) -> i32;
    type ReleaseDcFn = unsafe extern "system" fn(Obj, HDC) -> i32;
    let mut dc: HDC = std::ptr::null_mut();
    // SAFETY: IDirectDrawSurface::GetDC (vtable +0x44).
    let ok = unsafe { std::mem::transmute::<usize, GetDcFn>(game::virtual_fn(surf, 0x44))(surf, &mut dc) };
    if ok < 0 || dc.is_null() {
        return;
    }
    match st().shown {
        Screen::Online => {
            let s = net::status();
            if s != "Not connected" {
                text(dc, INFO_FONT, 427, 458, &s, AMBER, 1, 255);
            }
            draw_name_and_color(dc);
        }
        Screen::Profile => draw_name_and_color(dc),
        Screen::Rooms => draw_rooms(dc),
        Screen::LobbyHost | Screen::LobbyHostSaved | Screen::LobbyGuest | Screen::LobbyReady => draw_lobby(dc),
        Screen::None => {
            // Only while joining a room, or when its connection is lost (the standings and
            // the other fish show the room otherwise).
            if matches!(net::role(), net::Role::Host | net::Role::Guest) && !net::connected() {
                text(dc, INFO_FONT, 427, 458, &net::status(), AMBER, 1, 255);
            }
        }
    }
    if !game::stage().is_null() && net::connected() {
        let others = net::remotes();
        let here = game::stage_name();
        for o in &others {
            if o.age_ms < 2000 && o.state.alive != 0 && here == o.state.stage_name() {
                draw_ghost(dc, o);
            }
        }
        draw_standings(dc, &others);
    }
    if now() < st().toast_until {
        let t = st().toast.clone();
        // Under the room rows on the rooms list; mid-screen otherwise.
        let y = if st().shown == Screen::Rooms { POP_Y + ROW_Y + ROWS as i32 * ROW_STEP + 8 } else { 226 };
        text(dc, INFO_FONT, 427, y, &t, GOLD, 1, 255);
    }
    if net::connected() && st().shown == Screen::None && !game::stage().is_null() && !st().playing {
        draw_waiting(dc);
    }
    if net::connected() || !st().chat.is_empty() {
        if !game::stage().is_null() {
            draw_own_bubble(dc);
        }
        draw_chat(dc);
    }
    // SAFETY: IDirectDrawSurface::ReleaseDC (vtable +0x68).
    unsafe { std::mem::transmute::<usize, ReleaseDcFn>(game::virtual_fn(surf, 0x68))(surf, dc) };
}

// ---- every frame ----------------------------------------------------------------------

// ---- players eating each other ---------------------------------------------------------

// ---- the host's pause ------------------------------------------------------------------

unsafe extern "fastcall" fn present_hook(display: Obj, _edx: Obj) {
    if st().first_frame == 0 {
        st().first_frame = now();
    }
    wrap_window();
    fake_mouse_hook();
    while let Some(a) = net::pop_action() {
        st().running_remote = true;
        run_action(&a);
        st().running_remote = false;
    }
    follow_late();
    auto_pilot();
    auto_say();
    auto_drop();
    auto_pause();
    if net::connected() {
        send_my_state();
    }
    watch_stage();
    check_bites();
    watch_pause();
    // The shared sea (taken out while it runs: it calls into the game).
    let mut sea = std::mem::take(&mut st().sea);
    sea.tick(now(), st().playing);
    st().sea = sea;
    if !game::player().is_null() && std::env::var("FFMOD_DUMP").is_ok() {
        static mut DONE: u32 = 0;
        // SAFETY: the game's thread only.
        unsafe {
            if DONE == 0 {
                DONE = now();
            } else if DONE != 1 && now().wrapping_sub(DONE) > 14000 {
                probe::dump_stage();
                DONE = 1;
            }
        }
    }
    watch_room();
    draw_overlay(display);
    // SAFETY: the game's own present.
    unsafe { std::mem::transmute::<usize, game::PresentFn>(st().orig_present)(display) }
}

// ---- your own fish's colour -----------------------------------------------------------

// ---- setup ----------------------------------------------------------------------------

fn init() {
    let mut buf = [0u16; 260];
    // SAFETY: plain Win32 call.
    let n = unsafe {
        windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), 260)
    };
    let exe = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    log::open(&dir.join("ffmod.log"));
    let ini = CString::new(saf::to_latin1(&dir.join("ffmod.ini").to_string_lossy())).unwrap_or_default();
    // SAFETY: before the game starts; nothing else runs yet.
    unsafe {
        *STATE.0.get() = Some(Mod {
            dir,
            ini,
            name: "Player".into(),
            color: 0,
            host_address: String::new(),
            auto: String::new(),
            auto_players: 2,
            auto_start: "onlineGoNew".into(),
            orig_action: 0,
            orig_stage_action: 0,
            orig_present: 0,
            orig_set_anim_path: 0,
            orig_set_hot_spot: 0,
            orig_set_collision: 0,
            orig_set_eat_finish: 0,
            orig_set_unsafe_eat: 0,
            species: 0,
            body_fish: std::ptr::null_mut(),
            body: Body::default(),
            sea: sea::Sea::default(),
            bitten: BTreeMap::new(),
            chat: Vec::new(),
            chat_typing: false,
            chat_draft: String::new(),
            hwnd: 0,
            say_at: 0,
            last_state: -1,
            host_paused: false,
            in_race: Vec::new(),
            late_at: 0,
            dropped: false,
            tried_resume: false,
            drop_from: 0,
            rejoin: None,
            waiting_logged: String::new(),
            was_paused: false,
            pause_test_at: 0,
            pause_test_done: 0,
            pause_sent: false,
            pause_sent_at: 0,
            pause_pressed_at: 0,
            said: false,
            orig_wnd_proc: 0,
            wnd_unicode: false,
            running_remote: false,
            first_frame: 0,
            fake_mouse: (0, 0),
            fake_mouse_at: 0,
            orig_get_cursor: 0,
            last_send: 0,
            toast: String::new(),
            toast_until: 0,
            playing: false,
            save: SavedRace::default(),
            screens: [std::ptr::null_mut(); 8],
            shown: Screen::None,
            rooms_shown: Vec::new(),
            ready: false,
            editing: false,
            draft: String::new(),
            ghosts: BTreeMap::new(),
            follow_stage: String::new(),
            follow_since: 0,
            follow_seen: 0,
            last_x: 0.0,
            last_y: 0.0,
            at_start: SavedRace::default(),
            scores_since: 0,
            step: 0,
            step_at: 0,
            typing: String::new(),
            rooms_logged: usize::MAX,
            preview_logged: -1,
        });
    }
    st().save = load_save();
    let mut user = [0u8; 256];
    let mut len = user.len() as u32;
    // SAFETY: plain Win32 call.
    let windows_user = if unsafe { GetUserNameA(user.as_mut_ptr(), &mut len) } != 0 && len > 0 {
        saf::latin1(&user[..len as usize - 1])
    } else {
        "Player".into()
    };
    st().name = ini_get("online", "name", &windows_user);
    st().color = ini_int("online", "color", 0);
    if !(0..COLORS.len() as i32).contains(&st().color) {
        st().color = 0;
    }
    st().host_address = ini_get("online", "host", "");
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(v) = env("FFMOD_AUTO") {
        st().auto = v;
    }
    if let Some(v) = env("FFMOD_NAME") {
        st().name = v;
    }
    if let Some(v) = env("FFMOD_HOST") {
        st().host_address = v;
    }
    st().species = ini_int("online", "species", 0).rem_euclid(SPECIES.len() as i32);
    if let Some(v) = env("FFMOD_SPECIES") {
        st().species = v.parse::<i32>().unwrap_or(0).rem_euclid(SPECIES.len() as i32);
    }
    if let Some(v) = env("FFMOD_COLOR") {
        st().color = v.parse::<i32>().unwrap_or(0).rem_euclid(COLORS.len() as i32);
    }
    if let Some(v) = env("FFMOD_PLAYERS") {
        st().auto_players = v.parse().unwrap_or(2);
    }
    if let Some(v) = env("FFMOD_START") {
        st().auto_start = v;
    }
    log!(
        "ffmod loaded: name={} color={} species={} host={} auto={}",
        st().name,
        st().color,
        st().species,
        st().host_address,
        st().auto
    );
    if st().save.ok {
        let s = st().save.clone();
        log!(
            "saved race: mode {}, stage {} ({}), score {}, lives {}",
            s.mode,
            s.stage,
            s.stage_name,
            s.keeper[1],
            s.keeper[0]
        );
    }
    if !archive::open(&st().dir.join("FFArchive.saf")) {
        log!("could not read FFArchive.saf");
    }
    st().orig_action = game::swap_slot(game::ACTION_SLOT, action_hook as *const () as usize);
    st().orig_present = game::swap_slot(game::PRESENT_SLOT, present_hook as *const () as usize);
    st().orig_stage_action = game::swap_slot(game::STAGE_ACTION_SLOT, stage_action_hook as *const () as usize);
    st().orig_set_anim_path = game::swap_slot(game::PLAYER_ANIM_PATH_SLOT, set_anim_path_hook as *const () as usize);
    st().orig_set_hot_spot = game::swap_slot(game::PLAYER_HOT_SPOT_SLOT, set_hot_spot_hook as *const () as usize);
    st().orig_set_collision = game::swap_slot(game::PLAYER_COLLISION_SLOT, set_collision_hook as *const () as usize);
    st().orig_set_eat_finish = game::swap_slot(game::PLAYER_EAT_FINISH_SLOT, set_eat_finish_hook as *const () as usize);
    sea::ORIG_PLAYER_EAT.store(
        game::swap_slot(sea::PLAYER_EAT_SLOT, sea::player_eat_hook as *const () as usize),
        std::sync::atomic::Ordering::Relaxed,
    );
    st().orig_set_unsafe_eat = game::swap_slot(game::PLAYER_UNSAFE_EAT_SLOT, set_unsafe_eat_hook as *const () as usize);
    if !st().auto.is_empty() {
        autopilot::leave_the_mouse_alone();
    }
    if !game::fix_message_loop() {
        log!("message loop not as expected: left alone");
    }
    log!("hooks in place");
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(inst: HINSTANCE, reason: u32, _: *mut c_void) -> BOOL {
    use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
    use windows_sys::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};
    if reason == DLL_PROCESS_ATTACH {
        // SAFETY: plain Win32 call.
        unsafe { DisableThreadLibraryCalls(inst) };
        init();
    } else if reason == DLL_PROCESS_DETACH {
        net::shutdown();
        log!("ffmod unloaded");
    }
    TRUE
}

/// Lets a test check the DLL is the one it built.
#[unsafe(no_mangle)]
pub extern "C" fn ffmod_ping() {}
