//! The race: starting it together, the stage screens, the other players' fish and the
//! standings, joining late, and the room changing (players leaving, the host going).

use super::*;

pub(crate) const SHARED_ACTIONS: [&str; 2] = ["newGame", "timeGame"];

pub(crate) fn is_shared(a: &str) -> bool {
    SHARED_ACTIONS.contains(&a)
}

/// On a stage's start screen: who waits here with you, and who still races (Continue
/// starts everyone waiting here).
pub(crate) fn draw_waiting(dc: HDC) {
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

pub(crate) unsafe extern "fastcall" fn action_hook(this: Obj, _edx: Obj, action: Str) {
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
pub(crate) fn is_stage_action(a: &str) -> bool {
    a == "stageStart" || a == "nextStage"
}

// Continue on a stage start screen: whoever clicks first starts their own stage, and
// starts everyone's who is waiting on the same stage's start screen. Nothing else on the
// stage screens is shared, so no game is ever pulled out of a stage it is playing.
pub(crate) unsafe extern "fastcall" fn stage_action_hook(this: Obj, _edx: Obj, action: Str) {
    let a = action.as_string();
    log!("stage action: {a}{}", if st().running_remote { " (from another player)" } else { "" });
    if net::connected() && a == "stageStart" && !st().running_remote && !game::stage().is_null() {
        net::send_action(&format!("stageStart|{}", game::stage_name()));
    }
    // SAFETY: the game's own handler.
    unsafe { std::mem::transmute::<usize, game::ActionFn>(st().orig_stage_action)(this, action) }
}

pub(crate) fn run_stage_action(action: &str) {
    // Only once the stage has loaded and its start screen is up (App state 4): run while it
    // is still loading (state 2), the stage's start ends the game.
    let stage_mgr = game::stage();
    if stage_mgr.is_null() {
        log!("not running {action}: no stage is up here");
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
pub(crate) fn begin(mode: i32) {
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

pub(crate) fn resume(mode: i32, stage: i32) {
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
pub(crate) fn follow_late() {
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

pub(crate) fn run_action(action: &str) {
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
        if stage.is_empty() {
            log!("not following a Continue from a stage that had not loaded");
        } else if !st().playing && here == stage {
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

/// Where a point of the stage's world is on screen: the fish layer's scroll (stage +0x124)
/// plus where the world sits on screen (the layer at stage +0x144, under the score bar).
pub(crate) fn screen_of(x: f32, y: f32) -> (f32, f32) {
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

pub(crate) fn draw_ghost(dc: HDC, rf: &net::RemoteFish) {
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

pub(crate) fn short_stage(s: &str) -> String {
    s.split(':').next().unwrap_or(s).to_string() // "Stage 3"
}

/// The race standings at the top right, under the HUD: everyone's score, best first.
pub(crate) fn draw_standings(dc: HDC, others: &[net::RemoteFish]) {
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

pub(crate) fn send_my_state() {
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
pub(crate) fn watch_stage() {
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
pub(crate) fn watch_room() {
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
    if matches!(st().shown, Screen::LobbyGuest | Screen::LobbyReady | Screen::Profile)
        && !in_room
        && st().rejoin.is_none()
    {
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
pub(crate) fn late_join(rest: &str) {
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
