//! Chat: T, a message, Enter; shown at the bottom left and in a bubble over the sender's fish.

use super::*;

// In a room, T starts a message (in the room or racing); Enter sends it to everyone, Esc
// drops it. Messages show at the bottom left for a few seconds, in the sender's colour.
pub(crate) const CHAT_MAX: usize = 60;
pub(crate) const CHAT_SHOW_MS: u32 = 8000;
pub(crate) const CHAT_LINES: usize = 5;
pub(crate) const CHAT_BOTTOM: i32 = 410; // the newest line

pub(crate) struct ChatLine {
    pub(crate) id: i32, // who said it
    pub(crate) name: String,
    pub(crate) color: i32,
    pub(crate) text: String,
    pub(crate) at: u32,
}

pub(crate) fn chat_key(c: u32) {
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

pub(crate) fn add_chat(id: i32, name: String, color: i32, text: String) {
    log!("chat: {name}: {text}");
    let lines = &mut st().chat;
    lines.push(ChatLine { id, name, color, text, at: now() });
    if lines.len() > CHAT_LINES {
        lines.remove(0);
    }
}

/// Someone else's message ("chat|id|text").
pub(crate) fn chat_from(rest: &str) {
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
pub(crate) fn said_by(id: i32) -> Option<String> {
    let t = now();
    st().chat.iter().rev().find(|l| l.id == id && t.wrapping_sub(l.at) < CHAT_SHOW_MS).map(|l| l.text.clone())
}

/// A speech bubble: a white rounded box with the text, its tail pointing down at (cx, bottom).
pub(crate) fn draw_bubble(dc: HDC, cx: i32, bottom: i32, said: &str) {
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
pub(crate) fn draw_own_bubble(dc: HDC) {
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

pub(crate) fn draw_chat(dc: HDC) {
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
