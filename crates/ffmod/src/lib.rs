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
mod game;
mod log;
mod net;
mod probe;
mod sea;
mod sprites;

use game::{Obj, Str, field};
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

/// Fish species a player can be, as (shown name, the game's player fish config). 0 is the
/// stage's own fish. Saved in ffmod.ini, [online] species=.
const SPECIES: [(&str, &str); 8] = [
    ("The stage's fish", ""),
    ("Angel", "config/fish/angelplayer.xml"),
    ("Eddie", "config/fish/anglerplayer.xml"),
    ("J.D.", "config/fish/jdplayer.xml"),
    ("Leon", "config/fish/lionplayer.xml"),
    ("Orca", "config/fish/orcaplayer.xml"),
    ("Spike", "config/fish/pufferplayer.xml"),
    ("Max", "config/fish/sharkplayer.xml"),
];

/// What makes a species look and bite as it does, from its player fish config: its art,
/// where its mouth is (hotSpot), the box it is hit in (collision) and its eating frames.
#[derive(Clone, Default)]
struct Body {
    anim_path: String,
    hot_spot: [f32; 4],
    collision: Option<[f32; 4]>,
    eat_finish: i32,
    unsafe_eat: (i32, i32),
}

fn floats(s: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

fn xml_attr(xml: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let a = xml.find(&key)? + key.len();
    Some(xml[a..a + xml[a..].find('"')?].to_string())
}

/// A species' body, read from its config the way the game reads it (0x417530), with the
/// game's defaults for what a config leaves out.
fn body(species: i32) -> Option<Body> {
    let cfg = SPECIES.get(species as usize)?.1;
    let xml = saf::latin1(&archive::read(cfg)?);
    let mut anim = saf::norm(&xml_attr(&xml, "animPath")?);
    if !anim.ends_with('/') {
        anim.push('/');
    }
    let pair = xml_attr(&xml, "unsafeEatFrames").unwrap_or_default();
    let nums: Vec<i32> =
        pair.trim_matches(|c| c == '(' || c == ')').split(',').filter_map(|x| x.trim().parse().ok()).collect();
    Some(Body {
        anim_path: anim,
        hot_spot: xml_attr(&xml, "hotSpot").and_then(|s| floats(&s)).unwrap_or([-24.0, -24.0, 24.0, 24.0]),
        collision: xml_attr(&xml, "collision").and_then(|s| floats(&s)),
        eat_finish: xml_attr(&xml, "eatFinishFrame").and_then(|s| s.trim().parse().ok()).unwrap_or(5),
        unsafe_eat: if nums.len() == 2 { (nums[0], nums[1]) } else { (0, 100) },
    })
}

/// The art folder a player's fish is drawn from: their species', or the stage's.
fn species_art(species: i32, stage: &str) -> String {
    if species > 0
        && let Some(b) = body(species)
    {
        return b.anim_path;
    }
    archive::species_for_stage(stage)
}

const GOLD: Color = rgb(255, 236, 140);
const WHITE: Color = rgb(255, 255, 255);
const GREEN: Color = rgb(190, 255, 190);
const AMBER: Color = rgb(255, 225, 170);
const INFO_FONT: &str = "resources/menus/infoText14.xml";
const HUD_FONT: &str = "resources/hud/textFont.xml";
const NAME_MAX: usize = 16;

/// The pop-ups, made by ffpatch. Only one is shown at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    None,
    Online,
    Rooms,
    LobbyHost,
    LobbyHostSaved,
    LobbyGuest,
    LobbyReady,
}

impl Screen {
    fn file(self) -> &'static str {
        match self {
            Screen::None => "",
            Screen::Online => "config\\onlineScreen.xml",
            Screen::Rooms => "config\\onlineRooms.xml",
            Screen::LobbyHost => "config\\onlineLobbyHost.xml",
            Screen::LobbyHostSaved => "config\\onlineLobbyHostSaved.xml",
            Screen::LobbyGuest => "config\\onlineLobbyGuest.xml",
            Screen::LobbyReady => "config\\onlineLobbyReady.xml",
        }
    }
    fn is_host_lobby(self) -> bool {
        matches!(self, Screen::LobbyHost | Screen::LobbyHostSaved)
    }
}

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
    last_send: u32,
    toast: String,
    toast_until: u32,
    playing: bool, // the local stage is running (the fish has moved)
    save: SavedRace,
    screens: [Obj; 7],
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

const SHARED_ACTIONS: [&str; 2] = ["newGame", "timeGame"];

fn is_shared(a: &str) -> bool {
    SHARED_ACTIONS.contains(&a)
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
    }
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

// In a room, T starts a message (in the room or racing); Enter sends it to everyone, Esc
// drops it. Messages show at the bottom left for a few seconds, in the sender's colour.
const CHAT_MAX: usize = 60;
const CHAT_SHOW_MS: u32 = 8000;
const CHAT_LINES: usize = 5;
const CHAT_BOTTOM: i32 = 410; // the newest line

struct ChatLine {
    id: i32, // who said it
    name: String,
    color: i32,
    text: String,
    at: u32,
}

fn chat_key(c: u32) {
    match c {
        8 => {
            st().chat_draft.pop();
        }
        13 => {
            let text = st().chat_draft.trim().to_string();
            st().chat_typing = false;
            st().chat_draft.clear();
            if !text.is_empty() {
                net::send_action(&format!("chat|{}|{text}", net::my_id()));
                let (name, color) = (st().name.clone(), st().color);
                add_chat(net::my_id(), name, color, text);
            }
        }
        27 => {
            st().chat_typing = false;
            st().chat_draft.clear();
        }
        32..127 if st().chat_draft.len() < CHAT_MAX && !(c == 32 && st().chat_draft.is_empty()) => {
            st().chat_draft.push(c as u8 as char)
        }
        _ => {}
    }
}

fn add_chat(id: i32, name: String, color: i32, text: String) {
    log!("chat: {name}: {text}");
    let lines = &mut st().chat;
    lines.push(ChatLine { id, name, color, text, at: now() });
    if lines.len() > CHAT_LINES {
        lines.remove(0);
    }
}

/// Someone else's message ("chat|id|text").
fn chat_from(rest: &str) {
    let Some((id, text)) = rest.split_once('|') else { return };
    let Ok(id) = id.parse::<i32>() else { return };
    if id == net::my_id() {
        return;
    }
    let p = net::roster().into_iter().find(|p| p.id == id);
    let (name, color) = p.map_or(("?".to_string(), 0), |p| (p.name, p.color));
    let text: String = text.chars().filter(|c| (' '..='~').contains(c)).take(CHAT_MAX).collect();
    add_chat(id, name, color, text);
}

/// What a player said last, while it shows.
fn said_by(id: i32) -> Option<String> {
    let t = now();
    st().chat.iter().rev().find(|l| l.id == id && t.wrapping_sub(l.at) < CHAT_SHOW_MS).map(|l| l.text.clone())
}

/// A speech bubble: a white rounded box with the text, its tail pointing down at (cx, bottom).
fn draw_bubble(dc: HDC, cx: i32, bottom: i32, said: &str) {
    let Some(f) = sprites::font(INFO_FONT) else { return };
    let w = sprites::text_width(f, said) + 18;
    let h = f.height + 12;
    // On screen, and below the score bar.
    let (left, top) = ((cx - w / 2).clamp(4, 850 - w), (bottom - 8 - h).max(86));
    let bottom = bottom.max(top + h + 8);
    // SAFETY: plain GDI on the back surface's DC.
    unsafe {
        let pen = CreatePen(PS_SOLID, 2, rgb(40, 60, 110));
        let brush = CreateSolidBrush(rgb(255, 255, 250));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush);
        RoundRect(dc, left, top, left + w, top + h, 14, 14);
        let tail =
            [POINT { x: cx - 6, y: top + h - 1 }, POINT { x: cx + 6, y: top + h - 1 }, POINT { x: cx, y: bottom }];
        Polygon(dc, tail.as_ptr(), 3);
        // Over the tail's top edge, so the box and the tail are one shape.
        let fill = RECT { left: cx - 5, top: top + h - 3, right: cx + 5, bottom: top + h };
        FillRect(dc, &fill, brush);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(pen);
        DeleteObject(brush);
    }
    text(dc, INFO_FONT, left + 9, top + 5, said, rgb(30, 40, 70), 0, 255);
}

/// Your own message, over your fish.
fn draw_own_bubble(dc: HDC) {
    let Some(said) = said_by(net::my_id()) else { return };
    let p = game::player();
    if p.is_null() {
        return;
    }
    let (x, y, sy): (f32, f32, f32) = (field(p, game::POS_X), field(p, game::POS_Y), field(p, game::SCALE_Y));
    let art = species_art(if net::connected() { st().species } else { 0 }, &game::stage_name());
    let w = sprites::anim(&art, "swim").and_then(|s| s.first().map(|f| f.w)).unwrap_or(80) as f32 * sy.abs();
    let (sx, top) = screen_of(x, y);
    draw_bubble(dc, (sx + w / 2.0) as i32, top as i32 - 4, &said);
}

/// On a stage's start screen: who waits here with you, and who still races (Continue
/// starts everyone waiting here).
fn draw_waiting(dc: HDC) {
    let here = game::stage_name();
    let others = net::remotes();
    let mut waiting = vec!["You".to_string()];
    let mut racing = Vec::new();
    for o in others.iter().filter(|o| o.age_ms < 3000) {
        let theirs = o.state.stage_name();
        if o.state.waiting != 0 && theirs == here {
            waiting.push(o.name.clone());
        } else if theirs.is_empty() {
            racing.push(format!("{} (not in a stage)", o.name));
        } else if theirs != here {
            racing.push(format!("{} ({})", o.name, short_stage(&theirs)));
        } else {
            racing.push(o.name.clone());
        }
    }
    let mut line = format!("Waiting here: {}", waiting.join(", "));
    if !racing.is_empty() {
        line += &format!("   -   Still racing: {}", racing.join(", "));
    }
    if line != st().waiting_logged {
        log!("start screen: {line}");
        st().waiting_logged = line.clone();
    }
    text(dc, INFO_FONT, 427, 446, &line, if racing.is_empty() { GREEN } else { AMBER }, 1, 255);
}

fn draw_chat(dc: HDC) {
    let t = now();
    st().chat.retain(|l| t.wrapping_sub(l.at) < CHAT_SHOW_MS);
    let typing = st().chat_typing;
    // Above the game's own "Press 'P' to pause" at the bottom left.
    let mut y = CHAT_BOTTOM - if typing { 22 } else { 0 };
    for l in st().chat.iter().rev() {
        let name = format!("{}: ", l.name);
        text(dc, INFO_FONT, 12, y, &name, name_color(l.color), 0, 255);
        let w = sprites::font(INFO_FONT).map_or(0, |f| sprites::text_width(f, &name));
        text(dc, INFO_FONT, 12 + w, y, &l.text, WHITE, 0, 255);
        y -= 20;
    }
    if typing {
        let caret = if (t / 500).is_multiple_of(2) { "_" } else { "" };
        text(dc, INFO_FONT, 12, CHAT_BOTTOM, &format!("Say: {}{caret}", st().chat_draft), GOLD, 0, 255);
    }
}

unsafe extern "system" fn key_proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
}

fn set_color(c: i32) {
    if !(0..COLORS.len() as i32).contains(&c) {
        return;
    }
    st().color = c;
    ini_put("online", "color", &c.to_string());
    log!("color: {c} ({})", COLOR_NAMES[c as usize]);
}

// ---- online screens -------------------------------------------------------------------

// Pop-up geometry, as in crates/ffpatch online.rs (the pop-up sits at 92 + 107, 50).
const POP_X: i32 = 199;
const POP_Y: i32 = 50;
const POP_W: i32 = 457;
const ROW_X: i32 = 38;
const ROW_Y: i32 = 78;
const ROW_W: i32 = 380;
const ROW_STEP: i32 = 44;
const ROWS: usize = 5;
const NAME_X: i32 = 128;
const NAME_Y: i32 = 216;
const NAME_W: i32 = 270;
const NAME_H: i32 = 36;
const SWATCH: i32 = 34;
const SWATCH_STEP: i32 = 40;
const SWATCH_Y: i32 = 262;
const SWATCH_X: i32 = 51;

fn hide_screen() {
    finish_editing(true);
    let shown = st().shown;
    st().shown = Screen::None;
    let s = if shown == Screen::None { std::ptr::null_mut() } else { st().screens[shown as usize] };
    if !s.is_null() {
        game::hide_screen(s, 0.1);
    }
}

fn show_screen(s: Screen) {
    if st().shown == s {
        return;
    }
    if st().screens[s as usize].is_null() {
        st().screens[s as usize] = game::load_screen(s.file());
    }
    let obj = st().screens[s as usize];
    if obj.is_null() {
        log!("could not load {}", s.file());
        return;
    }
    hide_screen();
    game::show_screen(obj, 0.2);
    st().shown = s;
    log!("screen: {}", s.file());
}

fn show_online_home() {
    match net::role() {
        net::Role::Host => show_screen(if st().save.ok { Screen::LobbyHostSaved } else { Screen::LobbyHost }),
        net::Role::Guest => show_screen(if st().ready { Screen::LobbyReady } else { Screen::LobbyGuest }),
        net::Role::Browsing => show_screen(Screen::Rooms),
        net::Role::None => show_screen(Screen::Online),
    }
}

/// Returns true when the action was handled here and must not reach the game.
fn on_action(a: &str) -> bool {
    if a == "onlineName" {
        if st().editing {
            finish_editing(true);
        } else {
            st().editing = true;
            st().draft = st().name.clone();
        }
        return true;
    }
    finish_editing(true); // any other button keeps the name being typed
    if a == "onlineSpeciesPrev" || a == "onlineSpeciesNext" {
        set_species(st().species + if a == "onlineSpeciesNext" { 1 } else { -1 });
        return true;
    }
    if a == "pauseResume" && st().host_paused && !st().running_remote {
        log!("resume refused: the host paused the game");
        toast(&format!("{} paused the game: it goes on when they resume", net::host_name()));
        return true;
    }
    if let Some(n) = a.strip_prefix("onlineColor") {
        set_color(n.parse().unwrap_or(-1));
        return true;
    }
    match a {
        "online" => {
            show_online_home();
            return true;
        }
        "onlineHost" => {
            net::host_start(&st().name, st().color, st().species);
            show_online_home();
            return true;
        }
        "onlineJoin" => {
            net::browse_start(&st().name, st().color, st().species, &st().host_address);
            st().rooms_shown.clear();
            show_screen(Screen::Rooms);
            return true;
        }
        "onlineReady" => {
            net::set_ready(true);
            st().ready = true;
            show_screen(Screen::LobbyReady);
            return true;
        }
        "onlineUnready" => {
            net::set_ready(false);
            st().ready = false;
            show_screen(Screen::LobbyGuest);
            return true;
        }
        "onlineGoNew" | "onlineGoTime" => {
            hide_screen();
            run_action(&format!("begin|{}", if a == "onlineGoNew" { 0 } else { 1 }));
            return true;
        }
        "onlineGoSaved" => {
            if st().save.ok {
                run_action(&format!("resume|{}|{}", st().save.mode, st().save.stage));
            }
            return true;
        }
        "onlineLeave" => {
            net::stop();
            st().ready = false;
            show_screen(Screen::Online);
            return true;
        }
        "onlineBack" => {
            hide_screen();
            return true;
        }
        _ => {}
    }
    if let Some(i) = a.strip_prefix("onlineRoom") {
        let i: usize = i.parse().unwrap_or(usize::MAX);
        if let Some(room) = st().rooms_shown.get(i).cloned().filter(|r| {
            if r.version != net::VERSION {
                toast("That room runs another version of the patches.");
                log!("not joining {}: room version {} (this game: {})", r.name, r.version, net::VERSION);
            }
            r.version == net::VERSION
        }) {
            log!("joining {} at {}", room.name, room.address);
            st().ready = false;
            net::join_room(&room);
            show_screen(Screen::LobbyGuest);
        }
        return true;
    }
    if net::connected() && is_shared(a) && !st().running_remote {
        if net::role() == net::Role::Guest {
            toast(&format!("{} (the host) starts the race", net::host_name()));
            return true;
        }
        begin(if a == "timeGame" { 1 } else { 0 });
        return true;
    }
    if is_shared(a) {
        hide_screen();
    }
    false
}

unsafe extern "fastcall" fn action_hook(this: Obj, _edx: Obj, action: Str) {
    let a = action.as_string();
    log!("action: {a}{}", if st().running_remote { " (from another player)" } else { "" });
    if on_action(&a) {
        game::destroy_str(action);
        return;
    }
    // SAFETY: the game's own handler; it frees the string.
    unsafe { std::mem::transmute::<usize, game::ActionFn>(st().orig_action)(this, action) }
}

// The stage screens (stage start, stage complete, game over) report their buttons to
// their own listener, StageScreen::onAction (0x429c50). It only uses the stage manager
// it was made for (at +0x14), so another player's click can be run with a stand-in.
fn is_stage_action(a: &str) -> bool {
    a == "stageStart" || a == "nextStage"
}

// Continue on a stage start screen: whoever clicks first starts their own stage, and
// starts everyone's who is waiting on the same stage's start screen. Nothing else on the
// stage screens is shared, so no game is ever pulled out of a stage it is playing.
unsafe extern "fastcall" fn stage_action_hook(this: Obj, _edx: Obj, action: Str) {
    let a = action.as_string();
    log!("stage action: {a}{}", if st().running_remote { " (from another player)" } else { "" });
    if net::connected() && a == "stageStart" && !st().running_remote {
        net::send_action(&format!("stageStart|{}", game::stage_name()));
    }
    // SAFETY: the game's own handler.
    unsafe { std::mem::transmute::<usize, game::ActionFn>(st().orig_stage_action)(this, action) }
}

fn run_stage_action(action: &str) {
    let stage_mgr: Obj = field(game::app(), 0x20);
    if stage_mgr.is_null() {
        return;
    }
    #[repr(C, align(8))]
    struct StandIn([u8; 0x40]);
    let mut stand_in = StandIn([0; 0x40]);
    stand_in.0[0x14..0x18].copy_from_slice(&(stage_mgr as usize as u32).to_le_bytes());
    // SAFETY: the handler only reads the stage manager at +0x14.
    unsafe { stage_action_hook(stand_in.0.as_mut_ptr() as Obj, std::ptr::null_mut(), game::make_str(action)) };
}

/// The host's Saved Race: everyone starts the host's saved stage, with their own saved
/// score and lives when they have a saved race in the same mode (a fresh start otherwise).
/// The host's New Game or Time Attack in a room: everyone starts its first stage. (Not
/// through the game's newGame: once stages have been reached on a PC, that opens the stage
/// chooser instead.)
fn begin(mode: i32) {
    if net::role() == net::Role::Host && !st().running_remote {
        net::set_racing(true);
        net::send_action(&format!("begin|{mode}"));
    }
    if st().running_remote && st().playing {
        log!("not starting: a stage is being played here");
        return;
    }
    hide_screen();
    game::start_game(mode, 0);
    log!("race begins: mode {mode}{}", if st().running_remote { " (from another player)" } else { "" });
}

fn resume(mode: i32, stage: i32) {
    if net::role() == net::Role::Host && !st().running_remote {
        net::set_racing(true);
        net::send_action(&format!("resume|{mode}|{stage}"));
    }
    if st().running_remote && st().playing {
        log!("not resuming: a stage is being played here");
        return;
    }
    hide_screen();
    game::start_game(mode, stage);
    let k = game::keeper();
    if !k.is_null() && st().save.ok && st().save.mode == mode {
        // SAFETY: the score keeper's first ints.
        unsafe { std::ptr::copy_nonoverlapping(st().save.keeper.as_ptr(), k, game::KEEPER_INTS) };
    }
    let (score, lives) = if k.is_null() { (0, 0) } else { (field::<i32>(k as Obj, 4), field::<i32>(k as Obj, 0)) };
    log!("resumed race: mode {mode}, stage {stage}, score {score}, lives {lives}");
}

/// A Continue from another player that arrived while this game was still loading.
fn follow_late() {
    if st().follow_stage.is_empty() {
        return;
    }
    let t = now();
    if st().playing || t.wrapping_sub(st().follow_since) > 30000 {
        st().follow_stage.clear();
        return;
    }
    if game::stage_name() != st().follow_stage {
        st().follow_seen = 0;
        return;
    }
    if st().follow_seen == 0 {
        st().follow_seen = t;
    }
    if t.wrapping_sub(st().follow_seen) < 700 {
        return; // let the start screen finish appearing
    }
    log!("following into {} after loading", st().follow_stage);
    st().follow_stage.clear();
    st().follow_seen = 0;
    st().running_remote = true;
    run_stage_action("stageStart");
    st().running_remote = false;
}

fn run_action(action: &str) {
    if let Some(rest) = action.strip_prefix("latejoin|") {
        late_join(rest);
        return;
    }
    if let Some(v) = action.strip_prefix("pause|") {
        host_pause(v == "1");
        return;
    }
    if let Some(m) = action.strip_prefix("begin|") {
        if let Ok(mode) = m.parse::<i32>()
            && (mode == 0 || mode == 1)
        {
            begin(mode);
        }
        return;
    }
    if let Some(rest) = action.strip_prefix("chat|") {
        chat_from(rest);
        return;
    }
    if let Some(rest) = action.strip_prefix("ateplayer|") {
        let mut it = rest.split('|').map(|v| v.parse::<i32>());
        if let (Some(Ok(eater)), Some(Ok(victim))) = (it.next(), it.next())
            && eater == net::my_id()
        {
            ate_player(victim);
        }
        return;
    }
    if let Some(rest) = action.strip_prefix("bite|") {
        let mut it = rest.split('|').map(|v| v.parse::<i32>());
        if let (Some(Ok(victim)), Some(Ok(eater))) = (it.next(), it.next())
            && victim == net::my_id()
        {
            bitten_by(eater);
        }
        return;
    }
    if let Some(rest) = action.strip_prefix("ate|") {
        // A player ate one of the shared sea's fish.
        let mut it = rest.split('|').map(|v| v.parse::<usize>());
        if let (Some(Ok(spawner)), Some(Ok(slot))) = (it.next(), it.next()) {
            sea::eaten_elsewhere(spawner, slot);
        }
        return;
    }
    if let Some(rest) = action.strip_prefix("resume|") {
        let mut it = rest.split('|').map(|v| v.parse::<i32>());
        if let (Some(Ok(mode)), Some(Ok(stage))) = (it.next(), it.next())
            && (mode == 0 || mode == 1)
            && (0..100).contains(&stage)
        {
            resume(mode, stage);
        }
        return;
    }
    if let Some(stage) = action.strip_prefix("stageStart|") {
        // Another player continued into a stage: follow only from that stage's start screen.
        let here = game::stage_name();
        if !st().playing && here == stage {
            run_stage_action("stageStart");
        } else if !st().playing && here.is_empty() {
            // Still loading (a slow PC): follow once this stage's start screen is up.
            st().follow_stage = stage.to_string();
            st().follow_since = now();
            log!("will follow into {stage} once it has loaded");
        } else {
            log!("not following into {stage} (here: {here}, {})", if st().playing { "playing" } else { "not playing" });
        }
        return;
    }
    if is_stage_action(action) {
        run_stage_action(action);
        return;
    }
    // SAFETY: the App's listener interface is at +0xc.
    unsafe { action_hook((game::app() as *mut u8).add(0xc) as Obj, std::ptr::null_mut(), game::make_str(action)) };
}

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

/// Where a point of the stage's world is on screen: the fish layer's scroll (stage +0x124)
/// plus where the world sits on screen (the layer at stage +0x144, under the score bar).
fn screen_of(x: f32, y: f32) -> (f32, f32) {
    let stage = game::stage();
    if stage.is_null() {
        return (x, y);
    }
    let mut out = (x, y);
    for off in [game::STAGE_LAYER, 0x144] {
        let l: Obj = field(stage, off);
        if !l.is_null() {
            out.0 += field::<f32>(l, game::POS_X);
            out.1 += field::<f32>(l, game::POS_Y);
        }
    }
    out
}

fn draw_ghost(dc: HDC, rf: &net::RemoteFish) {
    let r = &rf.state;
    let stage = game::stage();
    if stage.is_null() {
        return;
    }
    let species = species_art(rf.species, &r.stage_name());
    let Some(swim) = sprites::anim(&species, "swim").filter(|s| !s.is_empty()) else { return };
    let turn = sprites::anim(&species, "turn").unwrap_or_default();
    let eat = sprites::anim(&species, "eat").unwrap_or_default();

    // Play the game's turn animation when the fish changes direction, and its eat
    // animation when that player's score goes up; swim otherwise.
    let t = now();
    let g = st().ghosts.entry(rf.id).or_default();
    if g.last_sx != 0.0 && (g.last_sx < 0.0) != (r.sx < 0.0) {
        g.turn_at = t;
    }
    if r.score > g.last_score && g.placed {
        g.eat_at = t;
    }
    g.last_sx = r.sx;
    g.last_score = r.score;
    let (set, started) = if !eat.is_empty() && t.wrapping_sub(g.eat_at) < eat.len() as u32 * 33 {
        (&eat, g.eat_at)
    } else if !turn.is_empty() && t.wrapping_sub(g.turn_at) < turn.len() as u32 * 33 {
        (&turn, g.turn_at)
    } else {
        (&swim, 0)
    };
    let idx = if started != 0 {
        (t.wrapping_sub(started) / 33) as usize % set.len()
    } else {
        (t.wrapping_add(rf.id as u32 * 170) / 33) as usize % set.len()
    };
    let mut fr = set[idx];
    if rf.color > 0 && (rf.color as usize) < COLORS.len() {
        fr = sprites::tinted(fr, COLORS[rf.color as usize]);
    }
    let s = if r.sy.abs() > 0.01 { r.sy.abs() } else { 0.4 };
    let (w, h) = ((fr.w as f32 * s) as i32, (fr.h as f32 * s) as i32);
    // Ease towards the last position received (updates come 20 times a second).
    if !g.placed || (r.x - g.dx).abs() > 150.0 || (r.y - g.dy).abs() > 150.0 {
        g.dx = r.x;
        g.dy = r.y;
        g.placed = true;
    } else {
        g.dx += (r.x - g.dx) * 0.35;
        g.dy += (r.y - g.dy) * 0.35;
    }
    let (sx, sy) = screen_of(g.dx, g.dy);
    let (cx, cy) = ((sx + w as f32 / 2.0) as i32, (sy + h as f32 / 2.0) as i32);
    let first = !g.logged;
    g.logged = true;
    let log_now = t.wrapping_sub(g.last_log) > 2000;
    if log_now {
        g.last_log = t;
    }
    sprites::draw_frame(dc, &fr, r.sx < 0.0, cx, cy, w, h, 170);
    text(dc, INFO_FONT, cx, cy - h / 2 - 20, &rf.name, name_color(rf.color), 1, 255);
    if let Some(said) = said_by(rf.id) {
        draw_bubble(dc, cx, cy - h / 2 - 22, &said);
    }
    if first {
        log!(
            "drawing {}'s fish ({} at {:.0},{:.0}, colour {}, species {})",
            rf.name,
            r.stage_name(),
            r.x,
            r.y,
            rf.color,
            rf.species
        );
    }
    if log_now {
        log!("fish of {} at {:.0},{:.0}", rf.name, r.x, r.y);
    }
}

fn short_stage(s: &str) -> String {
    s.split(':').next().unwrap_or(s).to_string() // "Stage 3"
}

/// The race standings at the top right, under the HUD: everyone's score, best first.
fn draw_standings(dc: HDC, others: &[net::RemoteFish]) {
    struct Line {
        name: String,
        stage: String,
        score: i32,
        me: bool,
        color: i32,
    }
    let here = game::stage_name();
    let mut lines =
        vec![Line { name: st().name.clone(), stage: String::new(), score: game::score(), me: true, color: st().color }];
    for o in others.iter().filter(|o| o.age_ms < 5000) {
        let theirs = o.state.stage_name();
        let stage = if !theirs.is_empty() && here != theirs { short_stage(&theirs) } else { String::new() };
        lines.push(Line { name: o.name.clone(), stage, score: o.state.score, me: false, color: o.color });
    }
    if lines.len() < 2 {
        return;
    }
    lines.sort_by_key(|l| std::cmp::Reverse(l.score)); // stable: ties keep their order
    for (i, l) in lines.iter().enumerate() {
        let stage = if l.stage.is_empty() { String::new() } else { format!(" ({})", l.stage) };
        let line = format!("{}. {}{stage}: {}", i + 1, l.name, format_score(l.score));
        let tint = if l.me && l.color == 0 { WHITE } else { name_color(l.color) };
        text(dc, HUD_FONT, 842, 80 + i as i32 * 22, &line, tint, 2, 255);
    }
}

fn draw_rooms(dc: HDC) {
    let mut rooms = net::rooms();
    rooms.truncate(ROWS);
    if rooms.len() != st().rooms_logged {
        log!("rooms listed: {}", rooms.len());
        st().rooms_logged = rooms.len();
    }
    st().rooms_shown = rooms.clone();
    if rooms.is_empty() {
        text(dc, INFO_FONT, POP_X + POP_W / 2, POP_Y + ROW_Y + 2 * ROW_STEP + 10, &net::status(), WHITE, 1, 255);
        return;
    }
    for (i, r) in rooms.iter().enumerate() {
        let (x, y) = (POP_X + ROW_X, POP_Y + ROW_Y + i as i32 * ROW_STEP);
        text(dc, HUD_FONT, x + 14, y + 7, &r.name, WHITE, 0, 255);
        let full = r.players >= r.max;
        let right = format!("{}{} / {} players", if r.racing { "racing, " } else { "" }, r.players, r.max);
        let (label, tint) = if r.version != net::VERSION {
            ("other version", rgb(255, 170, 150))
        } else if full {
            ("full", rgb(255, 170, 150))
        } else {
            (right.as_str(), GOLD)
        };
        text(dc, INFO_FONT, x + ROW_W - 14, y + 10, label, tint, 2, 255);
    }
}

/// A small picture of a fish (a species' first swim frame, in a colour), centred on (cx, cy).
fn draw_icon(dc: HDC, cx: i32, cy: i32, species: i32, color: i32) {
    let Some(swim) = sprites::anim(&species_art(species, ""), "swim").filter(|s| !s.is_empty()) else { return };
    let mut f = swim[0];
    if color > 0 && (color as usize) < COLORS.len() {
        f = sprites::tinted(f, COLORS[color as usize]);
    }
    let s = (40.0 / f.w as f32).min(26.0 / f.h as f32);
    sprites::draw_frame(dc, &f, false, cx, cy, (f.w as f32 * s) as i32, (f.h as f32 * s) as i32, 255);
}

/// A label on one of the game's shell buttons, where its own button font lacks a letter:
/// the title font, in the buttons' dark green.
fn draw_button_label(dc: HDC, cx: i32, top: i32, label: &str) {
    text(dc, "resources/menus/menuFont.xml", cx, top, label, rgb(34, 72, 44), 1, 255);
}

fn draw_lobby(dc: HDC) {
    let roster = net::roster();
    let cx = POP_X + POP_W / 2;
    if !net::connected() {
        text(dc, INFO_FONT, cx, POP_Y + 140, &net::status(), WHITE, 1, 255);
        return;
    }
    let room = roster.first().map(|p| format!("{}'s room", p.name)).unwrap_or_default();
    text(
        dc,
        INFO_FONT,
        cx,
        POP_Y + 44,
        &format!("{room}  -  {} of {} players", roster.len(), net::MAX_PLAYERS),
        WHITE,
        1,
        255,
    );
    let me = net::my_id();
    for i in 0..net::MAX_PLAYERS {
        let (y, x) = (POP_Y + 74 + i as i32 * 30, POP_X + 70);
        let Some(p) = roster.get(i) else {
            text(dc, HUD_FONT, x, y, "Open", WHITE, 0, 90);
            continue;
        };
        // Their fish, in their colour and species, beside their name.
        draw_icon(dc, x - 26, y + 9, p.species, p.color);
        let you = if p.id == me { " (you)" } else { "" };
        text(
            dc,
            HUD_FONT,
            x,
            y,
            &format!("{}{you}", p.name),
            if p.id == me && p.color == 0 { WHITE } else { name_color(p.color) },
            0,
            255,
        );
        let (tag, tint) = if p.id == 0 {
            ("Host", GOLD)
        } else if p.ready {
            ("Ready", GREEN)
        } else {
            ("Not ready", rgb(200, 200, 200))
        };
        text(dc, INFO_FONT, POP_X + POP_W - 70, y + 3, tag, tint, 2, 255);
    }
    let ready = roster.iter().filter(|p| p.id != 0 && p.ready).count();
    let shown = st().shown;
    let host = net::host_name();
    match shown {
        Screen::LobbyGuest => draw_button_label(dc, POP_X + 139, POP_Y + 334, "Ready"),
        Screen::LobbyReady => draw_button_label(dc, POP_X + 139, POP_Y + 334, "Cancel"),
        _ => {}
    }
    if shown == Screen::LobbyGuest {
        text(
            dc,
            INFO_FONT,
            cx,
            POP_Y + 240,
            &format!("Click Ready when you're set. {host} starts the race."),
            WHITE,
            1,
            255,
        );
    }
    if shown == Screen::LobbyReady {
        text(
            dc,
            INFO_FONT,
            cx,
            POP_Y + 240,
            &format!("You're ready. Waiting for {host} to start the race..."),
            GREEN,
            1,
            255,
        );
    }
    let save = st().save.clone();
    let saved = if save.ok {
        format!(
            "{}{}, {} points",
            short_stage(&save.stage_name),
            if save.mode == 1 { " (Time Attack)" } else { "" },
            format_score(save.keeper[1])
        )
    } else {
        String::new()
    };
    if matches!(shown, Screen::LobbyGuest | Screen::LobbyReady) && save.ok {
        text(dc, INFO_FONT, cx, POP_Y + 266, &format!("Your saved race: {saved}"), GOLD, 1, 255);
    }
    if shown == Screen::LobbyHostSaved {
        text(dc, INFO_FONT, POP_X + 228, POP_Y + 302, &saved, GOLD, 1, 255);
    }
    if shown.is_host_lobby() && roster.len() > 1 {
        let all = ready == roster.len() - 1;
        text(
            dc,
            INFO_FONT,
            POP_X + 60,
            POP_Y + 342,
            &format!("{ready} of {} ready", roster.len() - 1),
            if all { GREEN } else { WHITE },
            0,
            255,
        );
    }
}

/// The Online screen's name box (with a caret while typing) and the chosen fish colour.
fn draw_name_and_color(dc: HDC) {
    let f = sprites::font(HUD_FONT);
    let x = POP_X + NAME_X + 14;
    let y = POP_Y + NAME_Y + (NAME_H - f.map_or(16, |f| f.height)) / 2;
    let shown = if st().editing { st().draft.clone() } else { st().name.clone() };
    text(dc, HUD_FONT, x, y, &shown, name_color(st().color), 0, 255);
    let width = f.map_or(0, |f| sprites::text_width(f, &shown));
    // SAFETY: plain GDI on the back surface's DC.
    unsafe {
        if st().editing {
            if (now() / 500).is_multiple_of(2) {
                let cx = x + width + 2;
                let caret =
                    RECT { left: cx, top: POP_Y + NAME_Y + 8, right: cx + 2, bottom: POP_Y + NAME_Y + NAME_H - 8 };
                FillRect(dc, &caret, GetStockObject(WHITE_BRUSH) as HBRUSH);
            }
        } else {
            let hint = "click to change";
            let hint_left =
                POP_X + NAME_X + NAME_W - 12 - sprites::font(INFO_FONT).map_or(0, |i| sprites::text_width(i, hint));
            if x + width < hint_left - 12 {
                text(dc, INFO_FONT, POP_X + NAME_X + NAME_W - 12, POP_Y + NAME_Y + 11, hint, WHITE, 2, 110);
            }
        }
        // A white ring around the chosen colour, and its name underneath.
        let (sx, sy) = (POP_X + SWATCH_X + st().color * SWATCH_STEP, POP_Y + SWATCH_Y);
        let pen = CreatePen(PS_SOLID, 2, WHITE);
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        Ellipse(dc, sx - 3, sy - 3, sx + SWATCH + 3, sy + SWATCH + 3);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(pen);
    }
    let label = format!("Fish colour: {}", COLOR_NAMES[st().color as usize]);
    text(dc, INFO_FONT, POP_X + POP_W / 2, POP_Y + SWATCH_Y + SWATCH + 6, &label, name_color(st().color), 1, 255);
    draw_preview(dc, &shown);
}

// The preview: your fish swimming beside the Create and Connect buttons, between the
// species arrows (crates/ffpatch online.rs SPECIES_*), in the colour picked and with
// your name over it, as the others will see it. The stage's own fish shows as the first
// stage's angelfish.
const PREVIEW_X: i32 = 379; // in the pop-up: the space right of the big buttons
const PREVIEW_Y: i32 = 146;
const PREVIEW_SIZE: f32 = 80.0; // the widest the fish is drawn

fn draw_preview(dc: HDC, name: &str) {
    let sp = st().species;
    let art = species_art(sp, "");
    let c = st().color;
    let (cx, base_y) = (POP_X + PREVIEW_X, POP_Y + PREVIEW_Y);
    text(dc, INFO_FONT, cx, base_y + 42, SPECIES[sp as usize].0, WHITE, 1, 200);
    let Some(swim) = sprites::anim(&art, "swim").filter(|s| !s.is_empty()) else { return };
    let t = now();
    let mut fr = swim[(t / 33) as usize % swim.len()];
    if c > 0 && (c as usize) < COLORS.len() {
        fr = sprites::tinted(fr, COLORS[c as usize]);
    }
    let s = (PREVIEW_SIZE / fr.w.max(fr.h) as f32).min(1.0);
    let (w, h) = ((fr.w as f32 * s) as i32, (fr.h as f32 * s) as i32);
    // A gentle bob, as if it were treading water.
    let cy = base_y + ((t as f32 / 600.0).sin() * 4.0) as i32;
    sprites::draw_frame(dc, &fr, false, cx, cy, w, h, 255);
    text(dc, INFO_FONT, cx, cy - h / 2 - 18, name, name_color(c), 1, 255);
    let shown = c * 100 + sp;
    if st().preview_logged != shown {
        st().preview_logged = shown;
        log!("preview: {} {} fish, {w} x {h}", COLOR_NAMES[c as usize], SPECIES[sp as usize].0);
    }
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

// In a room, a fish clearly bigger than another player's eats it when its mouth reaches
// it: the eater's game sees the bite (the other fish is a ghost there) and says so
// ("bite|victim|eater"); the victim's game then runs the game's own death for its fish
// (PlayerFish +0x148, 0x413100, as when a big fish eats it: no bite while invincible or
// shielded, else a life lost and a respawn), and the eater gets the points.
const BITE_SIZE: f32 = 1.2; // how much bigger the eater must be
const BITE_POINTS: i32 = 100;
const BITE_AGAIN_MS: u32 = 3000; // a player can be bitten again after this
type BeEatenFn = unsafe extern "thiscall" fn(Obj, Obj) -> u32;

/// A fish's size on screen: its art's size times its scale.
fn fish_size(species: i32, stage: &str, scale: f32) -> Option<(f32, f32)> {
    let swim = sprites::anim(&species_art(species, stage), "swim")?;
    let f = swim.first()?;
    Some((f.w as f32 * scale.abs(), f.h as f32 * scale.abs()))
}

// ---- the host's pause ------------------------------------------------------------------

// In a room the host's pause holds everyone: the host's game says when its pause screen
// opens and closes ("pause|1" / "pause|0", and again every 2 s while paused, for anyone who
// arrives late); the others' games then pause (pressing P, as a player would) and cannot
// resume (their Resume waits), and resume when the host does (their pause screen's own
// pauseResume).
const PAUSE_SCREEN: usize = 0x9c; // App: the pause screen
const SCREEN_VISIBLE: usize = 0x69; // a screen's visible byte (its setVisible, virtual +0x68)

fn paused() -> bool {
    let app = game::app();
    if app.is_null() || game::stage().is_null() {
        return false;
    }
    let ps: Obj = field(app, PAUSE_SCREEN);
    !ps.is_null() && field::<u8>(ps, SCREEN_VISIBLE) != 0
}

fn press_pause_key() {
    let w = st().hwnd as HWND;
    // SAFETY: plain Win32 calls, to this game's own window.
    unsafe {
        PostMessageA(w, WM_KEYDOWN, 'P' as WPARAM, 0);
        PostMessageA(w, WM_CHAR, 'p' as WPARAM, 0);
        PostMessageA(w, WM_KEYUP, 'P' as WPARAM, 0);
    }
}

fn watch_pause() {
    if !net::connected() {
        st().host_paused = false;
        return;
    }
    let p = paused();
    if p != st().was_paused {
        st().was_paused = p;
        log!("{}", if p { "paused here" } else { "resumed here" });
    }
    let t = now();
    match net::role() {
        net::Role::Host => {
            if p != st().pause_sent || (p && t.wrapping_sub(st().pause_sent_at) > 2000) {
                if p != st().pause_sent {
                    log!("{}", if p { "host paused" } else { "host resumed" });
                }
                st().pause_sent = p;
                st().pause_sent_at = t;
                net::send_action(&format!("pause|{}", p as i32));
            }
        }
        net::Role::Guest => {
            if st().host_paused && p && std::env::var("FFMOD_TRY_RESUME").is_ok() && !st().tried_resume {
                st().tried_resume = true;
                run_action("pauseResume");
            }
            // Held by the host's pause: pause here too, once the stage runs.
            if st().host_paused && !p && st().playing && t.wrapping_sub(st().pause_pressed_at) > 800 {
                st().pause_pressed_at = t;
                press_pause_key();
            }
        }
        _ => {}
    }
}

/// The host paused or resumed ("pause|1" / "pause|0").
fn host_pause(on: bool) {
    if net::role() != net::Role::Guest {
        return;
    }
    if on != st().host_paused {
        log!("{}", if on { "paused by the host" } else { "resumed by the host" });
        if on {
            toast(&format!("{} paused the game", net::host_name()));
        }
    }
    st().host_paused = on;
    if !on && paused() {
        st().running_remote = true;
        run_action("pauseResume");
        st().running_remote = false;
    }
}

fn check_bites() {
    let p = game::player();
    if p.is_null() || !st().playing || !net::connected() {
        return;
    }
    let here = game::stage_name();
    let my_species = if st().species > 0 { st().species } else { 0 };
    let (x, y, sx): (f32, f32, f32) = (field(p, game::POS_X), field(p, game::POS_Y), field(p, game::SCALE_X));
    let Some((mw, mh)) = fish_size(my_species, &here, sx) else { return };
    if mw < 1.0 || mh < 1.0 {
        return; // not in play (dying or respawning)
    }
    // The mouth: the front of the fish (scaleX < 0: facing right). A fish's position is the
    // top-left of its picture, so its middle is half its size on.
    let ahead = if sx < 0.0 { 0.35 } else { -0.35 } * mw;
    let (mut x, mut y) = (x + mw / 2.0, y + mh / 2.0);
    if std::env::var("FFMOD_CHASE").is_ok()
        && let Some(o) = net::remotes().into_iter().find(|o| o.state.alive != 0 && o.state.stage_name() == here)
        && let Some((w, h)) = fish_size(o.species, &here, o.state.sy)
    {
        // FFMOD_CHASE (fftest bite): swim our mouth onto the first other player's middle.
        (x, y) = (o.state.x + w / 2.0 - ahead, o.state.y + h / 2.0);
        type SetPos = unsafe extern "thiscall" fn(Obj, f32, f32);
        // SAFETY: the fish's own setPosition.
        unsafe { std::mem::transmute::<usize, SetPos>(game::virtual_fn(p, 0x18))(p, x - mw / 2.0, y - mh / 2.0) };
    }
    let mouth = (x + ahead, y);
    let t = now();
    for o in net::remotes() {
        let r = &o.state;
        if o.age_ms > 500 || r.alive == 0 || r.stage_name() != here {
            continue;
        }
        let Some((w, h)) = fish_size(o.species, &here, r.sy) else { continue };
        if mw * mh < BITE_SIZE * BITE_SIZE * w * h {
            continue;
        }
        let (rx, ry) = (r.x + w / 2.0, r.y + h / 2.0);
        if (mouth.0 - rx).abs() > 0.35 * w || (mouth.1 - ry).abs() > 0.3 * h {
            continue;
        }
        if st().bitten.get(&o.id).is_some_and(|at| t.wrapping_sub(*at) < BITE_AGAIN_MS) {
            continue;
        }
        st().bitten.insert(o.id, t);
        net::send_action(&format!("bite|{}|{}", o.id, net::my_id()));
        log!("bit {} ({:.0} x {:.0} against your {:.0} x {:.0})", o.name, w, h, mw, mh);
    }
}

/// Another player's fish ate ours.
fn bitten_by(eater: i32) {
    let p = game::player();
    if p.is_null() {
        return;
    }
    // The game's death wants the fish that ate ours: any fish of the sea stands in (the
    // eater itself is in another game).
    let stage = game::stage();
    let stand_in = sea::any_fish(stage).unwrap_or(p);
    // SAFETY: PlayerFish::beEaten(eater), as the game calls it.
    let eaten = unsafe { std::mem::transmute::<usize, BeEatenFn>(game::virtual_fn(p, 0x148))(p, stand_in) } & 0xff != 0;
    let name = net::roster().iter().find(|q| q.id == eater).map(|q| q.name.clone()).unwrap_or_default();
    log!("eaten by {name}{}", if eaten { "" } else { " (no: invincible or shielded)" });
    if eaten {
        toast(&format!("{name} ate you!"));
        net::send_action(&format!("ateplayer|{eater}|{}", net::my_id()));
    }
}

/// Our bite was a kill: the points, once the other player's game has said so.
fn ate_player(victim: i32) {
    let k = game::keeper();
    if !k.is_null() {
        // SAFETY: the score keeper's score.
        unsafe { *k.add(1) += BITE_POINTS };
    }
    let name = net::roster().iter().find(|q| q.id == victim).map(|q| q.name.clone()).unwrap_or_default();
    log!("you ate {name}");
    toast(&format!("You ate {name}!"));
}

fn send_my_state() {
    let t = now();
    if t.wrapping_sub(st().last_send) < 50 {
        return;
    }
    st().last_send = t;
    let mut s = net::FishState::default();
    let p = game::player();
    if !p.is_null() {
        s.set_stage(&game::stage_name());
        s.x = field(p, game::POS_X);
        s.y = field(p, game::POS_Y);
        s.sx = field(p, game::SCALE_X);
        s.sy = field(p, game::SCALE_Y);
        s.alive = (s.sy.abs() > 0.01) as u8;
        s.size = field(p, 0x174);
        s.waiting = (!st().playing) as u8;
    }
    s.score = game::score();
    net::send_state(&s);
}

/// Log once per stage when the player's fish starts moving (the stage is really running),
/// and in an online race remember that stage so the next room can carry on from it.
fn watch_stage() {
    // Every change of the game's state (4: playing a stage).
    let app = game::app();
    if !app.is_null() {
        let s: i32 = field(app, 0x54);
        if s != st().last_state {
            log!("game state {} -> {s}", st().last_state);
            st().last_state = s;
        }
    }
    let p = game::player();
    if p.is_null() {
        st().playing = false;
        return;
    }
    let (x, y): (f32, f32) = (field(p, game::POS_X), field(p, game::POS_Y));
    // The score keeper as the stage begins (kept while its start screen is up).
    let k = game::keeper();
    if !st().playing && !k.is_null() {
        let a = &mut st().at_start;
        for (i, v) in a.keeper.iter_mut().enumerate() {
            *v = field(k as Obj, i * 4);
        }
        a.mode = field(k as Obj, game::KEEPER_MODE);
        a.stage = field(game::app(), game::APP_STAGE_INDEX);
    }
    if !st().playing && ((x - st().last_x).abs() > 0.5 || (y - st().last_y).abs() > 0.5) && st().last_x != 0.0 {
        st().playing = true;
        let name = game::stage_name();
        log!("playing: {name}");
        if net::connected() && !k.is_null() && st().at_start.keeper[0] > 0 {
            let mut a = st().at_start.clone();
            a.stage_name = name.clone();
            write_save(&a);
            log!(
                "saved race: mode {}, stage {} ({name}), score {}, lives {}",
                a.mode,
                a.stage,
                a.keeper[1],
                a.keeper[0]
            );
        }
    }
    if !st().playing {
        st().scores_since = 0;
    } else if st().scores_since == 0 {
        st().scores_since = now();
    } else if st().scores_since != 1 && now().wrapping_sub(st().scores_since) > 4000 {
        let others = net::remotes();
        if !others.is_empty() && others.len() + 1 >= net::roster().len() {
            let line: String = others.iter().map(|o| format!(", {} {}", o.name, o.state.score)).collect();
            log!("scores: mine {}{line} ({} players)", game::score(), others.len() + 1);
            st().scores_since = 1;
        }
    }
    st().last_x = x;
    st().last_y = y;
}

/// The room changed: someone joined or left, or the host closed it.
fn watch_room() {
    // The host is gone: take over the room, or join whoever does.
    match net::take_migration() {
        Some(net::Migration::Host) => {
            log!("taking over the room as its host");
            net::host_start(&st().name.clone(), st().color, st().species);
            if matches!(st().shown, Screen::LobbyGuest | Screen::LobbyReady) {
                st().ready = false;
                show_online_home();
            }
        }
        Some(net::Migration::Join(room)) => {
            log!("joining {} (the new host) at {}", room.name, room.address);
            st().rejoin = Some((room, now(), 0));
        }
        None => {}
    }
    // Rejoining: a moment for the new host to open the room, then a few tries.
    if let Some((room, at, tries)) = st().rejoin.clone()
        && now().wrapping_sub(at) > 1500
        && !matches!(net::role(), net::Role::Guest)
    {
        if tries >= 6 {
            log!("could not join {}", room.name);
            st().rejoin = None;
        } else {
            st().rejoin = Some((room.clone(), now(), tries + 1));
            st().ready = false;
            net::join_room(&room);
        }
    }
    if net::connected() && net::role() == net::Role::Guest && st().rejoin.is_some() {
        log!("back in a room: {}", net::status());
        st().rejoin = None;
        if matches!(st().shown, Screen::LobbyReady) {
            show_screen(Screen::LobbyGuest);
        }
    }
    while let Some(e) = net::pop_event() {
        if st().shown == Screen::None {
            toast(&e); // a lobby shows its players already
        }
    }
    let in_room = matches!(net::role(), net::Role::Host | net::Role::Guest);
    if matches!(st().shown, Screen::LobbyGuest | Screen::LobbyReady) && !in_room && st().rejoin.is_none() {
        st().ready = false;
        show_screen(Screen::Online);
    }
    // Back in the lobby: the race is over and the room shows as open again.
    if st().shown.is_host_lobby() {
        net::set_racing(false);
    }
    // The host racing: a player who joins now goes straight to the host's stage.
    if net::role() == net::Role::Host && net::connected() {
        let ids: Vec<i32> = net::roster().iter().map(|p| p.id).filter(|id| *id != 0).collect();
        if game::stage().is_null() {
            st().in_race = ids; // joined before the race: they start it with everyone
        } else {
            for id in ids {
                if !st().in_race.contains(&id) {
                    st().in_race.push(id);
                    let k = game::keeper();
                    let mode = if k.is_null() { 0 } else { field::<i32>(k as Obj, game::KEEPER_MODE) };
                    let stage: i32 = field(game::app(), game::APP_STAGE_INDEX);
                    log!(
                        "{} joined mid-race: sent to stage {stage}",
                        net::roster().iter().find(|p| p.id == id).map_or("?".into(), |p| p.name.clone())
                    );
                    net::send_action(&format!("latejoin|{id}|{mode}|{stage}"));
                }
            }
        }
    } else {
        st().in_race.clear();
    }
}

/// The host sent this game, just joined, to the stage the room is racing.
fn late_join(rest: &str) {
    let v: Vec<i32> = rest.split('|').filter_map(|s| s.parse().ok()).collect();
    let [id, mode, stage] = v[..] else { return };
    if id != net::my_id() || st().playing || !(mode == 0 || mode == 1) || !(0..100).contains(&stage) {
        return;
    }
    hide_screen();
    game::start_game(mode, stage);
    st().late_at = now();
    log!("joined the race at stage {stage}");
    toast("The race is on: Continue to join it");
}

fn post_key(c: u8) {
    // SAFETY: plain Win32 calls.
    unsafe {
        let w = st().hwnd as HWND;
        PostMessageA(w, WM_KEYDOWN, c.to_ascii_uppercase() as WPARAM, 0);
        PostMessageA(w, WM_CHAR, c as WPARAM, 0);
        PostMessageA(w, WM_KEYUP, c.to_ascii_uppercase() as WPARAM, 0);
    }
}

/// FFMOD_AUTO=tour|timetour|play: start a stage, then pause it (fftest screens takes
/// screenshots along the way).
fn tour() {
    let t = now().wrapping_sub(st().first_frame);
    let step = st().step;
    if step == 0 && t > 4000 {
        // Straight to the first stage (newGame would open the stage chooser once stages
        // have been reached on this PC).
        game::start_game(if st().auto == "timetour" { 1 } else { 0 }, 0);
        log!("tour: stage start screen");
        st().step = 1;
    } else if step == 1 && t > 9000 {
        run_action("stageStart");
        st().step = 2;
    } else if step == 2 && t > 15000 {
        log!("tour: playing");
        st().step = 3;
    } else if step == 3 && t > 18000 && st().auto != "play" {
        post_key(b'p');
        log!("tour: paused");
        st().step = 4;
    }
}

/// FFMOD_AUTO=name: open Online, click the name box, type FFMOD_TYPE (as key presses to
/// the game's window), press Enter, pick colour FFMOD_PICK (fftest name).
/// FFMOD_PAUSE=a,b (fftest): press P a seconds into the race, and again b seconds in.
fn auto_pause() {
    let Ok(v) = std::env::var("FFMOD_PAUSE") else { return };
    if !st().playing {
        return;
    }
    if st().pause_test_at == 0 {
        st().pause_test_at = now();
    }
    let times: Vec<u32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let since = now().wrapping_sub(st().pause_test_at) / 1000;
    while (st().pause_test_done as usize) < times.len() && since >= times[st().pause_test_done as usize] {
        st().pause_test_done += 1;
        if paused() {
            log!("auto: resume");
            run_action("pauseResume");
        } else {
            log!("auto: pressing P");
            press_pause_key();
        }
    }
}

/// FFMOD_DROP_AT=s (fftest): s seconds into the race, this player's connection drops.
fn auto_drop() {
    let Some(at) = std::env::var("FFMOD_DROP_AT").ok().and_then(|v| v.parse::<u32>().ok()) else { return };
    if !st().playing || st().dropped {
        return;
    }
    if st().drop_from == 0 {
        st().drop_from = now();
    }
    if now().wrapping_sub(st().drop_from) >= at * 1000 {
        st().dropped = true;
        log!("auto: dropping the connection");
        net::drop_connection();
    }
}

/// FFMOD_SAY (fftest): once the stage runs, press T, type the message and Enter.
fn auto_say() {
    let Ok(say) = std::env::var("FFMOD_SAY") else { return };
    if !st().playing || st().said {
        return;
    }
    // A few seconds into the race (the fish are in by then).
    if st().say_at == 0 {
        st().say_at = now();
    }
    if now().wrapping_sub(st().say_at) < 4000 {
        return;
    }
    st().said = true;
    // SAFETY: plain Win32 calls.
    unsafe {
        let w = st().hwnd as HWND;
        // FFMOD_SAY_CANCEL: first a message dropped with Esc.
        let cancel = std::env::var("FFMOD_SAY_CANCEL").map(|c| format!("t{c}\u{1b}")).unwrap_or_default();
        for c in saf::to_latin1(&(cancel + "t" + &say + "\r")) {
            PostMessageA(w, WM_CHAR, c as WPARAM, 0);
        }
    }
}

fn auto_name() {
    let t = now().wrapping_sub(st().first_frame);
    let step = st().step;
    if step == 0 && t > 4000 {
        run_action("online");
        st().step = 1;
    } else if step == 1 && t > 5000 {
        run_action("onlineName");
        st().typing = "\u{8}".repeat(32) + &std::env::var("FFMOD_TYPE").unwrap_or_default() + "\r"; // clear the old name first
        st().step = 2;
    } else if step == 2 && t > 6000 {
        // SAFETY: plain Win32 calls.
        unsafe {
            let w = st().hwnd as HWND;
            for c in saf::to_latin1(&st().typing.clone()) {
                PostMessageA(w, WM_CHAR, c as WPARAM, 0);
            }
        }
        st().step_at = now();
        st().step = 3;
    } else if step == 3 && now().wrapping_sub(st().step_at) > 1000 {
        let pick = std::env::var("FFMOD_PICK").unwrap_or_else(|_| "0".into());
        run_action(&format!("onlineColor{pick}"));
        let steps: i32 = std::env::var("FFMOD_PICK_SPECIES").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        for _ in 0..steps {
            run_action("onlineSpeciesNext");
        }
        log!("auto: name and colour set");
        st().step = 4;
    }
}

/// FFMOD_AUTO=host|join: used by fftest to play every side on one PC.
fn auto_pilot() {
    let auto = st().auto.clone();
    match auto.as_str() {
        "tour" | "timetour" | "play" => return tour(),
        "name" => return auto_name(),
        "host" | "join" => {}
        _ => return,
    }
    let t = now().wrapping_sub(st().first_frame);
    let step = st().step;
    let since = now().wrapping_sub(st().step_at);
    if step == 0 && t > 4000 {
        run_action("online");
        st().step = 1;
    } else if step == 1 && t > 5000 {
        run_action(if auto == "host" { "onlineHost" } else { "onlineJoin" });
        st().step = 2;
    } else if step == 2 && auto == "host" {
        let roster = net::roster();
        let ready = roster.iter().filter(|p| p.ready).count();
        if roster.len() >= st().auto_players && ready == roster.len() {
            log!("auto: everyone is ready ({} players)", roster.len());
            st().step_at = now();
            st().step = 3;
        }
    } else if step == 3 && since > 2500 {
        let how = st().auto_start.clone();
        run_action(&how);
        st().step_at = now();
        st().step = 4;
    } else if auto == "join" && st().late_at != 0 && now().wrapping_sub(st().late_at) > 3000 {
        // Sent to a race already on: Continue into it.
        st().late_at = 0;
        run_action("stageStart");
    } else if step == 4 && since > 5000 {
        run_action("stageStart");
        st().step = 5;
    } else if step == 2 && auto == "join" && st().shown == Screen::Rooms && !st().rooms_shown.is_empty() {
        st().step_at = now();
        st().step = 6;
    } else if step == 6 && since > 1500 {
        run_action("onlineRoom0");
        st().step_at = now();
        st().step = 7;
    } else if step == 7 && net::connected() && since > 1500 {
        run_action("onlineReady");
        st().step_at = now();
        st().step = 8;
    } else if step == 8 && std::env::var("FFMOD_UNREADY").is_ok() && since > 1500 {
        // FFMOD_UNREADY (fftest): Cancel, then Ready again.
        run_action("onlineUnready");
        st().step_at = now();
        st().step = 9;
    } else if step == 9 && since > 1500 {
        run_action("onlineReady");
        st().step = 10;
    }
}

unsafe extern "fastcall" fn present_hook(display: Obj, _edx: Obj) {
    if st().first_frame == 0 {
        st().first_frame = now();
    }
    wrap_window();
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

// The game can recolour a player fish itself: an hsvOffset in its config makes a colour
// filter (0x448960) that the fish is given (virtual +0x1f0) before it loads its art
// (+0xe8, the animPath), and the filter's first virtual function recolours each pixel as
// the art loads. In an online room the player's fish is given such a filter with our own
// pixel function, which tints it the way the other players' games tint its ghost.
#[allow(clippy::too_many_arguments)]
unsafe extern "fastcall" fn tint_pixel(
    _this: Obj,
    _edx: Obj,
    _x: i32,
    _y: i32,
    r: u32,
    g: u32,
    b: u32,
    a: u32,
    out_r: *mut u8,
    out_g: *mut u8,
    out_b: *mut u8,
    out_a: *mut u8,
) {
    let (mut cr, mut cg, mut cb) = (r as u8, g as u8, b as u8);
    let c = st().color;
    if c > 0 && (c as usize) < COLORS.len() {
        sprites::colorize(&mut cr, &mut cg, &mut cb, COLORS[c as usize]);
    }
    // SAFETY: the game passes four writable bytes.
    unsafe {
        *out_r = cr;
        *out_g = cg;
        *out_b = cb;
        *out_a = a as u8;
    }
}

/// The filter's vtable: one entry, our pixel function (made once, never freed).
fn tint_filter_vtable() -> *const usize {
    static VTABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VTABLE.get_or_init(|| Box::leak(Box::new([tint_pixel as *const () as usize])).as_ptr() as usize) as *const usize
}

unsafe extern "fastcall" fn set_anim_path_hook(fish: Obj, _edx: Obj, path: Str) {
    let c = st().color;
    let sp = st().species;
    let online = net::connected();
    if c > 0 && online {
        let filter = game::alloc(game::FILTER_SIZE);
        if !filter.is_null() {
            // SAFETY: the game's own filter, with our pixel function in its vtable.
            unsafe {
                game::filter_ctor()(filter, 1);
                *(filter as *mut *const usize) = tint_filter_vtable();
                std::mem::transmute::<usize, game::SetFilterFn>(game::virtual_fn(fish, game::SET_FILTER_SLOT))(
                    fish, filter,
                );
            }
        }
    }
    // Another species: its art now, and its mouth, hit box and eating frames as the game
    // sets them next (the setters below); the stage's speed stays.
    st().body_fish = std::ptr::null_mut();
    let mut path = path;
    if sp > 0
        && online
        && let Some(b) = body(sp)
    {
        game::destroy_str(path);
        path = game::make_str(&b.anim_path);
        st().body_fish = fish;
        st().body = b;
    }
    if (c > 0 || sp > 0) && online {
        log!("your fish: {} {}", COLOR_NAMES[c as usize], SPECIES[sp as usize].0);
    }
    // SAFETY: the game's own setAnimPath.
    unsafe { std::mem::transmute::<usize, game::SetAnimPathFn>(st().orig_set_anim_path)(fish, path) }
}

unsafe extern "fastcall" fn set_hot_spot_hook(fish: Obj, _edx: Obj, rect: game::Rect4) {
    let rect = if fish == st().body_fish { game::Rect4(st().body.hot_spot) } else { rect };
    // SAFETY: the game's own setHotSpot.
    unsafe { std::mem::transmute::<usize, game::SetRectFn>(st().orig_set_hot_spot)(fish, rect) }
}

unsafe extern "fastcall" fn set_collision_hook(fish: Obj, _edx: Obj, rect: *mut u8) {
    if fish == st().body_fish
        && let Some(col) = st().body.collision
    {
        // SAFETY: a rect object: its vtable, then four floats.
        unsafe { std::ptr::copy_nonoverlapping(col.as_ptr(), rect.add(4) as *mut f32, 4) };
        log!("your fish's body: hot spot {:?}, collision {:?}", st().body.hot_spot, col);
    }
    // SAFETY: the game's own setCollision.
    unsafe { std::mem::transmute::<usize, game::SetPtrFn>(st().orig_set_collision)(fish, rect) }
}

unsafe extern "fastcall" fn set_eat_finish_hook(fish: Obj, _edx: Obj, frame: i32) {
    let frame = if fish == st().body_fish { st().body.eat_finish } else { frame };
    // SAFETY: the game's own setEatFinishFrame.
    unsafe { std::mem::transmute::<usize, game::SetIntFn>(st().orig_set_eat_finish)(fish, frame) }
}

unsafe extern "fastcall" fn set_unsafe_eat_hook(fish: Obj, _edx: Obj, first: i32, last: i32) {
    let (first, last) = if fish == st().body_fish { st().body.unsafe_eat } else { (first, last) };
    // SAFETY: the game's own setUnsafeEatFrames.
    unsafe { std::mem::transmute::<usize, game::SetTwoIntsFn>(st().orig_set_unsafe_eat)(fish, first, last) }
}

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
            last_send: 0,
            toast: String::new(),
            toast_until: 0,
            playing: false,
            save: SavedRace::default(),
            screens: [std::ptr::null_mut(); 7],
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
