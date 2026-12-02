//! The online pop-ups: the Online screen (name, colour, species), the rooms list and the
//! room, and what is drawn on them.

use super::*;

/// The pop-ups, made by ffpatch. Only one is shown at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Screen {
    None,
    Online,
    Rooms,
    LobbyHost,
    LobbyHostSaved,
    LobbyGuest,
    LobbyReady,
}

impl Screen {
    pub(crate) fn file(self) -> &'static str {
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
    pub(crate) fn is_host_lobby(self) -> bool {
        matches!(self, Screen::LobbyHost | Screen::LobbyHostSaved)
    }
}

// Pop-up geometry, as in crates/ffpatch online.rs (the pop-up sits at 92 + 107, 50).
pub(crate) const POP_X: i32 = 199;
pub(crate) const POP_Y: i32 = 50;
pub(crate) const POP_W: i32 = 457;
pub(crate) const ROW_X: i32 = 38;
pub(crate) const ROW_Y: i32 = 78;
pub(crate) const ROW_W: i32 = 380;
pub(crate) const ROW_STEP: i32 = 44;
pub(crate) const ROWS: usize = 5;
pub(crate) const NAME_X: i32 = 128;
pub(crate) const NAME_Y: i32 = 216;
pub(crate) const NAME_W: i32 = 270;
pub(crate) const NAME_H: i32 = 36;
pub(crate) const SWATCH: i32 = 34;
pub(crate) const SWATCH_STEP: i32 = 40;
pub(crate) const SWATCH_Y: i32 = 262;
pub(crate) const SWATCH_X: i32 = 51;

pub(crate) fn hide_screen() {
    finish_editing(true);
    let shown = st().shown;
    st().shown = Screen::None;
    let s = if shown == Screen::None { std::ptr::null_mut() } else { st().screens[shown as usize] };
    if !s.is_null() {
        game::hide_screen(s, 0.1);
    }
}

pub(crate) fn show_screen(s: Screen) {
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

pub(crate) fn show_online_home() {
    match net::role() {
        net::Role::Host => show_screen(if st().save.ok { Screen::LobbyHostSaved } else { Screen::LobbyHost }),
        net::Role::Guest => show_screen(if st().ready { Screen::LobbyReady } else { Screen::LobbyGuest }),
        net::Role::Browsing => show_screen(Screen::Rooms),
        net::Role::None => show_screen(Screen::Online),
    }
}

/// Returns true when the action was handled here and must not reach the game.
pub(crate) fn on_action(a: &str) -> bool {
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

pub(crate) fn draw_rooms(dc: HDC) {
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
pub(crate) fn draw_icon(dc: HDC, cx: i32, cy: i32, species: i32, color: i32) {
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
pub(crate) fn draw_button_label(dc: HDC, cx: i32, top: i32, label: &str) {
    text(dc, "resources/menus/menuFont.xml", cx, top, label, rgb(34, 72, 44), 1, 255);
}

pub(crate) fn draw_lobby(dc: HDC) {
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
pub(crate) fn draw_name_and_color(dc: HDC) {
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
    // Which release this is, so players can check they run the same one (bottom left, by Back).
    let release = concat!("Patches v", env!("CARGO_PKG_VERSION"));
    text(dc, INFO_FONT, POP_X + 24, POP_Y + 342, release, WHITE, 0, 140);
}

// The preview: your fish swimming beside the Create and Connect buttons, between the
// species arrows (crates/ffpatch online.rs SPECIES_*), in the colour picked and with
// your name over it, as the others will see it. The stage's own fish shows as the first
// stage's angelfish.
pub(crate) const PREVIEW_X: i32 = 379; // in the pop-up: the space right of the big buttons
pub(crate) const PREVIEW_Y: i32 = 146;
pub(crate) const PREVIEW_SIZE: f32 = 80.0; // the widest the fish is drawn

pub(crate) fn draw_preview(dc: HDC, name: &str) {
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
