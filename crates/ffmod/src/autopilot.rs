//! FFMOD_AUTO and friends: the games driving themselves, for fftest.

use super::*;

pub(crate) fn post_key(c: u8) {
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
pub(crate) fn tour() {
    let t = now().wrapping_sub(st().first_frame);
    let step = st().step;
    if step == 0 && t > 4000 && game::state() == 1 {
        // Straight to the first stage (newGame would open the stage chooser once stages
        // have been reached on this PC).
        game::start_game(if st().auto == "timetour" { 1 } else { 0 }, 0);
        log!("tour: stage start screen");
        st().step = 1;
    } else if step == 1 && t > 9000 && !game::stage().is_null() {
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
pub(crate) fn auto_pause() {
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
pub(crate) fn auto_drop() {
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
pub(crate) fn auto_say() {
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

pub(crate) fn auto_name() {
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
pub(crate) fn auto_pilot() {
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
    } else if auto == "join" && st().late_at != 0 && now().wrapping_sub(st().late_at) > 3000 && !game::stage().is_null()
    {
        // Sent to a race already on: Continue into it.
        st().late_at = 0;
        run_action("stageStart");
    } else if step == 4 && since > 5000 && !game::stage().is_null() {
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
    } else if step == 8
        && since > 1500
        && let Ok(edit) = std::env::var("FFMOD_EDIT")
    {
        // FFMOD_EDIT=name|colour|species steps (fftest edit): Edit in the room, change all
        // three, and go back to the room.
        run_action("onlineEdit");
        st().typing = edit;
        st().step_at = now();
        st().step = 30;
    } else if step == 30 && since > 1500 {
        let parts: Vec<String> = st().typing.split('|').map(String::from).collect();
        run_action(&format!("onlineColor{}", parts.get(1).map_or("0", |s| s)));
        for _ in 0..parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0) {
            run_action("onlineSpeciesNext");
        }
        run_action("onlineName");
        let name = "\u{8}".repeat(32) + &parts[0] + "\r"; // clear the old name first
        // SAFETY: plain Win32 calls.
        unsafe {
            for c in saf::to_latin1(&name) {
                PostMessageA(st().hwnd as HWND, WM_CHAR, c as WPARAM, 0);
            }
        }
        st().step_at = now();
        st().step = 31;
    } else if step == 31 && since > 1500 {
        run_action("onlineEditDone");
        log!("auto: edited in the room");
        st().step = 32;
    }
}

/// fftest steers a test copy's fish without the PC's mouse: it posts this message with a
/// point in the window (x in the low word of lParam, y in the high), and for a second after
/// each one the game's GetCursorPos answers that point. Only in test copies (FFMOD_AUTO).
pub(crate) const FAKE_MOUSE_MSG: u32 = WM_APP + 0x46;

/// The exe's GetCursorPos import; every mouse read in the game goes through it, then
/// ScreenToClient on the game's window.
const GET_CURSOR_POS_IMPORT: usize = 0x49e1e0;

/// Put `fake_get_cursor_pos` in the import (once cnc-ddraw has put in its own: it is kept
/// for when no stand-in point has come).
pub(crate) fn fake_mouse_hook() {
    if st().auto.is_empty() {
        return;
    }
    leave_the_mouse_alone();
    if st().orig_get_cursor != 0 || st().hwnd == 0 {
        return;
    }
    st().orig_get_cursor = game::swap_slot(GET_CURSOR_POS_IMPORT, fake_get_cursor_pos as *const () as usize);
}

/// The exe's SetCursorPos and ClipCursor imports. The game puts the mouse on your fish and
/// keeps it in its window; in a test copy that would take the PC's mouse away from whoever
/// uses it, so test copies do neither. Checked every frame: cnc-ddraw puts its own hooks in
/// these imports once it starts.
const SET_CURSOR_POS_IMPORT: usize = 0x49e1ec;
const CLIP_CURSOR_IMPORT: usize = 0x49e1d8;

static BLOCKED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Logs the first time the game tries each (so fftest's logs show it was kept from it).
fn blocked(bit: u8, what: &str) {
    if BLOCKED.fetch_or(bit, std::sync::atomic::Ordering::Relaxed) & bit == 0 {
        log!("mouse: kept the game from {what} (a test copy leaves the PC's mouse alone)");
    }
}

unsafe extern "system" fn no_set_cursor_pos(_x: i32, _y: i32) -> BOOL {
    blocked(1, "moving the mouse");
    1
}

unsafe extern "system" fn no_clip_cursor(r: *const RECT) -> BOOL {
    if !r.is_null() {
        blocked(2, "keeping the mouse in its window");
    }
    1
}

pub(crate) fn leave_the_mouse_alone() {
    for (slot, f) in [
        (SET_CURSOR_POS_IMPORT, no_set_cursor_pos as *const () as usize),
        (CLIP_CURSOR_IMPORT, no_clip_cursor as *const () as usize),
    ] {
        // SAFETY: an import slot of the exe.
        if unsafe { *(slot as *const usize) } != f {
            game::swap_slot(slot, f);
        }
    }
}

unsafe extern "system" fn fake_get_cursor_pos(pt: *mut POINT) -> BOOL {
    // SAFETY: pt is the game's POINT; the original is the import that was there.
    unsafe {
        if st().fake_mouse_at != 0 && now().wrapping_sub(st().fake_mouse_at) < 1000 {
            (*pt).x = st().fake_mouse.0;
            (*pt).y = st().fake_mouse.1;
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(st().hwnd as HWND, pt);
            return 1;
        }
        let orig: unsafe extern "system" fn(*mut POINT) -> BOOL = std::mem::transmute(st().orig_get_cursor);
        orig(pt)
    }
}
