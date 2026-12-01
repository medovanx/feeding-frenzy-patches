//! The host's pause holds everyone.

use super::*;

// In a room the host's pause holds everyone: the host's game says when its pause screen
// opens and closes ("pause|1" / "pause|0", and again every 2 s while paused, for anyone who
// arrives late); the others' games then pause (pressing P, as a player would) and cannot
// resume (their Resume waits), and resume when the host does (their pause screen's own
// pauseResume).
pub(crate) const PAUSE_SCREEN: usize = 0x9c; // App: the pause screen
pub(crate) const SCREEN_VISIBLE: usize = 0x69; // a screen's visible byte (its setVisible, virtual +0x68)

pub(crate) fn paused() -> bool {
    let app = game::app();
    if app.is_null() || game::stage().is_null() {
        return false;
    }
    let ps: Obj = field(app, PAUSE_SCREEN);
    !ps.is_null() && field::<u8>(ps, SCREEN_VISIBLE) != 0
}

pub(crate) fn press_pause_key() {
    let w = st().hwnd as HWND;
    // SAFETY: plain Win32 calls, to this game's own window.
    unsafe {
        PostMessageA(w, WM_KEYDOWN, 'P' as WPARAM, 0);
        PostMessageA(w, WM_CHAR, 'p' as WPARAM, 0);
        PostMessageA(w, WM_KEYUP, 'P' as WPARAM, 0);
    }
}

pub(crate) fn watch_pause() {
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
pub(crate) fn host_pause(on: bool) {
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
