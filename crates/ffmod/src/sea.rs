//! The shared sea: in a room, the host's game runs the fish and everyone's sea shows them.
//!
//! A stage's fish come from its spawners (stage manager +0x2a0), each a fixed pool of fish
//! of one kind (+0x138). Every game builds the same stage, so the same pools in the same
//! order, and a fish is named the same everywhere by (spawner, slot). A pool fish is in
//! play while its byte at +0x178 is set; the stage drops it when the byte is cleared.
//!
//! - The host sends, 20 times a second, every pooled fish in play: where it is, its
//!   velocity and which way it faces.
//! - The other players' spawners spawn nothing: their spawn timer is kept far off. (Not
//!   their mode 4: a mode-4 spawner with no fish counts as finished (0x41dfd0), and a
//!   stage whose spawners are all finished is complete.) Each frame their pools are made to
//!   match the host's: a fish the host has is brought into play (revived with +0x17c and
//!   added to the stage, as the game's own spawn at 0x41e370 does) and put where the
//!   host's is now, swimming at the host fish's velocity (so the game's own movement
//!   carries it smoothly between updates); a fish the host does not have is dropped.
//! - In the host's game every other player has a stand-in: a spare pool fish, invisible,
//!   labelled "PlayerFish" (its class at +0x1a0, which a fish's sight check, 0x403cd0, reads
//!   through react(other), 0x403550, for every fish in the stage's list) and given that
//!   player's size and place. The host's fish then chase and flee every player as they do
//!   the host's own fish, and everyone's sea shows them doing it. Stand-ins are not part of
//!   the shared sea.
//! - A fish eaten in a player's game is gone from the host's list too: the player's game
//!   says so ("ate|spawner|slot"), the host drops it, and so does everyone else's sea.

use crate::game::{self, Obj, field};
use crate::{log, net};
use std::collections::HashMap;
use std::sync::Mutex;

/// The stand-ins in play, and the "can eat" function each hooked class had (by vtable).
static STANDINS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static CAN_EAT: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
const FISH_CAN_EAT: usize = 0x138; // virtual: canEat(other), used by the eating pass (0x437830)
type CanEat = unsafe extern "thiscall" fn(Obj, Obj) -> u8;

fn is_standin(f: Obj) -> bool {
    STANDINS.lock().unwrap().contains(&(f as usize))
}

/// A stand-in neither eats nor is eaten by the host's own fish: players eat each other
/// through their bites (lib.rs), and what a stand-in "ate" would be the player's to eat.
unsafe extern "fastcall" fn can_eat_hook(this: Obj, _edx: Obj, other: Obj) -> u8 {
    let vt = field::<usize>(this, 0);
    let orig = CAN_EAT.lock().unwrap().iter().find(|(v, _)| *v == vt).map(|(_, f)| *f);
    let Some(orig) = orig else { return 0 };
    if is_standin(this) || (is_standin(other) && this == game::player()) {
        return 0;
    }
    // SAFETY: the class's own canEat.
    unsafe { std::mem::transmute::<usize, CanEat>(orig)(this, other) }
}

/// Hook canEat on a fish's class (once per class).
fn hook_can_eat(fish: Obj) {
    let vt = field::<usize>(fish, 0);
    let mut hooked = CAN_EAT.lock().unwrap();
    if hooked.iter().any(|(v, _)| *v == vt) {
        return;
    }
    let orig = game::swap_slot(vt + FISH_CAN_EAT, can_eat_hook as *const () as usize);
    hooked.push((vt, orig));
}

// Stage manager fields.
const STAGE_SPAWNERS: usize = 0x2a0; // vector of the stage's spawners
const STAGE_ADD_FISH: usize = 0x160; // virtual: add a fish to play (fish, layer)
// Spawner fields.
const SPAWNER_POOL: usize = 0x138; // vector of its fish
const SPAWNER_TIMER: usize = 0x40; // seconds to its next spawn (its update, 0x41e8f0)
const SPAWNER_LAYER: usize = 0xec; // the layer its fish swim in
const NEVER: f32 = 1.0e9;
// Fish fields and virtuals.
const FISH_ALIVE: usize = 0x178; // byte: in play
const FISH_REVIVE: usize = 0x17c; // virtual: ready to be added to play
const FISH_STARTED: usize = 0x180; // virtual: added to play
const FISH_SET_POS: usize = 0x18; // virtual: setPosition(x, y)
const FISH_VEL_X: usize = 0x11c; // velocity, pixels a second
const FISH_VEL_Y: usize = 0x120;

const SEND_EVERY_MS: u32 = 50;
const FISH_CLASS: usize = 0x1a0; // std::string: the class other fish react to
const FISH_SIZE: usize = 0x174; // the size fish compare (to chase or to flee)
const FISH_OPACITY: usize = 0x48;
const FISH_TARGET: usize = 0x344;
/// The fish the player's own fish started eating since the last frame (PlayerFish eat,
/// virtual +0x160, 0x4154b0, which the eating pass 0x437830 calls).
static MY_BITES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub const PLAYER_EAT_SLOT: usize = 0x4a2910 + 0x160;
pub static ORIG_PLAYER_EAT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
type Eat = unsafe extern "thiscall" fn(Obj, Obj) -> u32;

pub unsafe extern "fastcall" fn player_eat_hook(this: Obj, _edx: Obj, victim: Obj) -> u32 {
    MY_BITES.lock().unwrap().push(victim as usize);
    let orig = ORIG_PLAYER_EAT.load(std::sync::atomic::Ordering::Relaxed);
    // SAFETY: the player's own eat.
    unsafe { std::mem::transmute::<usize, Eat>(orig)(this, victim) }
} // the fish it is reacting to (chasing or fleeing)

type Revive = unsafe extern "thiscall" fn(Obj);
type AddFish = unsafe extern "thiscall" fn(Obj, Obj, i32);
type SetPos = unsafe extern "thiscall" fn(Obj, f32, f32);

fn vector(obj: Obj, off: usize) -> Vec<Obj> {
    let (b, e): (usize, usize) = (field(obj, off), field(obj, off + 4));
    if b == 0 || e < b || (e - b) / 4 > 4096 {
        return Vec::new();
    }
    (b..e).step_by(4).map(|p| field::<Obj>(p as Obj, 0)).collect()
}

fn alive(fish: Obj) -> bool {
    field::<u8>(fish, FISH_ALIVE) != 0
}

/// The stage's spawners, each with its pool of fish.
fn pools(stage: Obj) -> Vec<(Obj, Vec<Obj>)> {
    vector(stage, STAGE_SPAWNERS).into_iter().map(|s| (s, vector(s, SPAWNER_POOL))).collect()
}

/// A fish in the host's sea, as sent.
#[derive(Clone, Copy)]
struct Seen {
    x: f32,
    y: f32,
    sx: f32,
    vx: f32,
    vy: f32,
}

const ENTRY: usize = 3 + 5 * 4; // spawner, slot, then x, y, scaleX, vx, vy

#[derive(Default)]
pub struct Sea {
    last_send: u32,
    stage: String,
    // A player's side.
    target: HashMap<(u8, u16), Seen>,      // the host's sea, as last received
    target_at: u32,                        // when it came
    shown: HashMap<(u8, u16), (f32, f32)>, // where each fish is drawn (eased towards the host's)
    mine: HashMap<usize, u32>,             // fish this player's fish was eating, and when
    eaten: HashMap<(u8, u16), u32>,        // eaten here: not brought back while the host catches up
    spawners_off: bool,
    heard: u32, // when the host's sea (of this stage) last came
    logged: bool,
    last_count: u32,
    online_stage: bool,
    // The host's side: each other player's stand-in (fish, its class before).
    standins: HashMap<i32, (Obj, String)>,
    standins_seen: Vec<Obj>, // stand-ins that have been in play (to tell eaten from not yet in)
    last_targets: u32,       // this stage was played in a room (its sea is logged)
}

/// How long without the host's sea before a player's game goes back to its own fish (the
/// host left, or is on another stage).
const LOST_MS: u32 = 1500;

fn hash(s: &str) -> u32 {
    s.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

impl Sea {
    /// Every frame. `now` in milliseconds; `playing` when this game's stage runs.
    pub fn tick(&mut self, now: u32, playing: bool) {
        let stage = game::stage();
        self.online_stage |= net::connected();
        if !stage.is_null() && self.online_stage && now.wrapping_sub(self.last_count) > 2000 {
            self.last_count = now;
            let here: Vec<String> = pools(stage)
                .iter()
                .enumerate()
                .flat_map(|(i, (_, p))| {
                    p.iter()
                        .enumerate()
                        .filter(|(_, f)| alive(**f) && !is_standin(**f))
                        .map(move |(j, _)| format!("{i}.{j}"))
                })
                .collect();
            log!("sea: in play here {} [{}]", here.len(), here.join(" "));
        }
        if stage.is_null() || !net::connected() || !playing {
            if !stage.is_null() {
                self.own_fish(stage);
            }
            self.forget_standins();
            self.target.clear();
            self.shown.clear();
            self.spawners_off = false;
            self.logged = false;
            let _ = net::take_sea();
            return;
        }
        let name = game::stage_name();
        if name != self.stage {
            self.stage = name.clone();
            self.forget_standins();
            self.online_stage = net::connected();
            self.target.clear();
            self.shown.clear();
            self.eaten.clear();
            self.spawners_off = false;
            self.logged = false;
        }
        match net::role() {
            net::Role::Host => {
                self.standins(stage, now, &name);
                self.host(stage, now, &name)
            }
            net::Role::Guest => self.guest(stage, now, &name),
            _ => {}
        }
    }

    /// The host: send every pooled fish in play.
    fn host(&mut self, stage: Obj, now: u32, name: &str) {
        if now.wrapping_sub(self.last_send) < SEND_EVERY_MS {
            return;
        }
        self.last_send = now;
        let mut body = hash(name).to_le_bytes().to_vec();
        let mut count = 0u16;
        let mut entries = Vec::new();
        for (i, (_, pool)) in pools(stage).iter().enumerate() {
            for (j, &fish) in pool.iter().enumerate() {
                if !alive(fish) || self.standins.values().any(|(s, _)| *s == fish) {
                    continue;
                }
                entries.push(i as u8);
                entries.extend_from_slice(&(j as u16).to_le_bytes());
                for v in [
                    field::<f32>(fish, game::POS_X),
                    field::<f32>(fish, game::POS_Y),
                    field::<f32>(fish, game::SCALE_X),
                    field::<f32>(fish, FISH_VEL_X),
                    field::<f32>(fish, FISH_VEL_Y),
                ] {
                    entries.extend_from_slice(&v.to_le_bytes());
                }
                count += 1;
            }
        }
        body.extend_from_slice(&count.to_le_bytes());
        body.extend_from_slice(&entries);
        net::send_sea(&body);
        if !self.logged {
            self.logged = true;
            log!("sea: sending {count} fish of {name}");
        }
    }

    /// A new stage, or out of the room: the stand-ins are no more (the pools go with the stage).
    fn forget_standins(&mut self) {
        self.standins.clear();
        self.standins_seen.clear();
        STANDINS.lock().unwrap().clear();
    }

    /// The host: a stand-in for every other player on this stage, where they are.
    fn standins(&mut self, stage: Obj, now: u32, name: &str) {
        let others: Vec<net::RemoteFish> = net::remotes()
            .into_iter()
            .filter(|o| o.age_ms < 2000 && o.state.alive != 0 && o.state.stage_name() == name)
            .collect();
        // Players gone, dead or elsewhere: their stand-in leaves (with its own class back).
        let gone: Vec<i32> = self.standins.keys().filter(|id| !others.iter().any(|o| o.id == **id)).copied().collect();
        for id in gone {
            let (fish, class) = self.standins.remove(&id).unwrap();
            STANDINS.lock().unwrap().retain(|f| *f != fish as usize);
            // SAFETY: the stand-in's in-play byte and class string.
            unsafe {
                *((fish as *mut u8).add(FISH_ALIVE)) = 0;
                game::assign_str((fish as *mut u8).add(FISH_CLASS) as *mut game::Str, &class);
            }
        }
        let pools = pools(stage);
        for o in &others {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.standins.entry(o.id) {
                // A spare fish from the biggest pool.
                let Some((spawner, fish)) = pools
                    .iter()
                    .max_by_key(|(_, p)| p.len())
                    .and_then(|(s, p)| p.iter().rev().find(|f| !alive(**f)).map(|f| (*s, *f)))
                else {
                    continue;
                };
                // SAFETY: the fish's class string.
                let class = unsafe { (*((fish as *const u8).add(FISH_CLASS) as *const game::Str)).as_string() };
                bring_in(stage, spawner, fish);
                game::assign_str(fish.cast::<u8>().wrapping_add(FISH_CLASS) as *mut game::Str, "PlayerFish");
                log!("sea: {} has a stand-in in this sea (was a {class})", o.name);
                hook_can_eat(fish);
                if let Some(p) = std::ptr::NonNull::new(game::player()) {
                    hook_can_eat(p.as_ptr());
                }
                STANDINS.lock().unwrap().push(fish as usize);
                slot.insert((fish, class));
            }
            let (fish, _) = self.standins[&o.id];
            if alive(fish) {
                if !self.standins_seen.contains(&fish) {
                    self.standins_seen.push(fish);
                }
            } else {
                // Eaten here: the player was eaten in their own game too (their sea shows
                // the same fish). Back in play at once.
                let spawner = pools.iter().find(|(_, p)| p.contains(&fish)).map(|(s, _)| *s);
                if let Some(s) = spawner {
                    bring_in(stage, s, fish);
                }
                if self.standins_seen.contains(&fish) {
                    self.standins_seen.retain(|f| *f != fish);
                    log!("sea: {}'s stand-in was eaten in this sea", o.name);
                }
            }
            // SAFETY: the stand-in's own fields and setPosition.
            unsafe {
                *((fish as *mut u8).add(FISH_OPACITY) as *mut f32) = 0.0;
                if o.state.size > 0.0 {
                    *((fish as *mut u8).add(FISH_SIZE) as *mut f32) = o.state.size;
                }
                // Middle on middle: a fish's position is the top-left of its picture (its
                // box at +0x6c..+0x78 has its size), and the player's size is their art's.
                let (x0, y0, x1, y1): (f32, f32, f32, f32) =
                    (field(fish, 0x6c), field(fish, 0x70), field(fish, 0x74), field(fish, 0x78));
                let (pw, ph) = crate::fish_size(o.species, name, o.state.sy).unwrap_or((0.0, 0.0));
                let x = o.state.x + pw / 2.0 - (x1 - x0).abs() / 2.0;
                let y = o.state.y + ph / 2.0 - (y1 - y0).abs() / 2.0;
                std::mem::transmute::<usize, SetPos>(game::virtual_fn(fish, FISH_SET_POS))(fish, x, y);
                *((fish as *mut u8).add(FISH_VEL_X) as *mut f32) = 0.0;
                *((fish as *mut u8).add(FISH_VEL_Y) as *mut f32) = 0.0;
            }
        }
        if !self.standins.is_empty() && now.wrapping_sub(self.last_targets) > 1000 {
            self.last_targets = now;
            for (id, (s, _)) in &self.standins {
                let who = others.iter().find(|o| o.id == *id).map_or("?", |o| o.name.as_str());
                let (sx, sy): (f32, f32) = (field(*s, game::POS_X), field(*s, game::POS_Y));
                for (i, (_, pool)) in pools.iter().enumerate() {
                    for (j, &f) in pool.iter().enumerate() {
                        if alive(f) && f != *s && field::<Obj>(f, FISH_TARGET) == *s {
                            let (fx, fy): (f32, f32) = (field(f, game::POS_X), field(f, game::POS_Y));
                            let dist = ((fx - sx).powi(2) + (fy - sy).powi(2)).sqrt();
                            log!("sea: fish {i}.{j} reacts to {who} at distance {dist:.0}");
                        }
                    }
                }
            }
        }
    }

    /// A player: make this sea the host's.
    fn guest(&mut self, stage: Obj, now: u32, name: &str) {
        if let Some(body) = net::take_sea()
            && self.read(&body, name)
        {
            self.target_at = now;
            self.heard = now;
        }
        if self.heard == 0 || now.wrapping_sub(self.heard) > LOST_MS {
            // No sea from the host (not yet, or it stopped): this game's own fish.
            self.own_fish(stage);
            return;
        }
        // Where the host's fish are now: as sent, moved on at their velocity since.
        let ahead = (now.wrapping_sub(self.target_at).min(250) as f32) / 1000.0;
        let pools = pools(stage);
        // Only the host's game spawns fish.
        for (s, _) in &pools {
            // SAFETY: the spawner's spawn timer.
            unsafe { *((*s as *mut u8).add(SPAWNER_TIMER) as *mut f32) = NEVER };
        }
        if !self.spawners_off {
            self.spawners_off = true;
            log!("sea: following the host's sea ({} spawners)", pools.len());
        }
        if self.target.is_empty() {
            return;
        }
        self.eaten.retain(|_, at| now.wrapping_sub(*at) < 1500);
        // The fish this player's own fish ate (its eat, hooked below): only those count.
        self.mine.retain(|_, at| now.wrapping_sub(*at) < 3000);
        for v in MY_BITES.lock().unwrap().drain(..) {
            self.mine.insert(v, now);
        }
        let mut brought = 0;
        for (i, (spawner, pool)) in pools.iter().enumerate() {
            for (j, &fish) in pool.iter().enumerate() {
                let key = (i as u8, j as u16);
                match self.target.get(&key) {
                    Some(seen) => {
                        if !alive(fish) {
                            if self.shown.contains_key(&key) && self.mine.contains_key(&(fish as usize)) {
                                // Eaten by this player: gone from the host's sea too.
                                self.shown.remove(&key);
                                self.eaten.insert(key, now);
                                net::send_action(&format!("ate|{i}|{j}"));
                                continue;
                            }
                            if self.shown.contains_key(&key) {
                                // Eaten by another fish in this game only: it is still in the
                                // host's sea, so back it comes (after a moment, unless the
                                // host's sea loses it too).
                                self.shown.remove(&key);
                                self.eaten.insert(key, now);
                                log!("sea: fish {i}.{j} was eaten by a fish here only; back soon");
                                continue;
                            }
                            if self.eaten.contains_key(&key) {
                                continue;
                            }
                            bring_in(stage, *spawner, fish);
                            brought += 1;
                        }
                        // Ease towards where the host's fish is now.
                        let (tx, ty) = (seen.x + seen.vx * ahead, seen.y + seen.vy * ahead);
                        let pos = self.shown.entry(key).or_insert((tx, ty));
                        if (pos.0 - tx).abs() > 200.0 || (pos.1 - ty).abs() > 200.0 {
                            *pos = (tx, ty);
                        } else {
                            pos.0 += (tx - pos.0) * 0.35;
                            pos.1 += (ty - pos.1) * 0.35;
                        }
                        // SAFETY: the fish's own setPosition and velocity, and its facing (the
                        // sign of its scale).
                        unsafe {
                            std::mem::transmute::<usize, SetPos>(game::virtual_fn(fish, FISH_SET_POS))(
                                fish, pos.0, pos.1,
                            );
                            *((fish as *mut u8).add(FISH_VEL_X) as *mut f32) = seen.vx;
                            *((fish as *mut u8).add(FISH_VEL_Y) as *mut f32) = seen.vy;
                            let sx = (fish as *mut u8).add(game::SCALE_X) as *mut f32;
                            if (*sx < 0.0) != (seen.sx < 0.0) {
                                *sx = -*sx;
                            }
                        }
                    }
                    None => {
                        self.shown.remove(&key);
                        if alive(fish) {
                            // SAFETY: the fish's in-play byte; the stage drops it next frame.
                            unsafe { *((fish as *mut u8).add(FISH_ALIVE)) = 0 };
                        }
                    }
                }
            }
        }
        if brought > 0 && !self.logged {
            self.logged = true;
            log!("sea: brought {brought} of the host's fish into play ({} in the host's sea)", self.target.len());
        }
    }

    /// Back to this game's own fish: its spawners spawn again soon (the fish copied from the
    /// host stay and swim on their own).
    fn own_fish(&mut self, stage: Obj) {
        if !self.spawners_off {
            return;
        }
        for (i, (s, _)) in pools(stage).iter().enumerate() {
            // SAFETY: the spawner's spawn timer.
            unsafe { *((*s as *mut u8).add(SPAWNER_TIMER) as *mut f32) = 0.5 + i as f32 * 0.5 };
        }
        self.spawners_off = false;
        self.target.clear();
        self.shown.clear();
        self.heard = 0;
        log!("sea: no sea from the host; this game's own fish again");
    }

    /// Take in the host's sea; false when it is of another stage.
    fn read(&mut self, body: &[u8], name: &str) -> bool {
        if body.len() < 6 || u32::from_le_bytes([body[0], body[1], body[2], body[3]]) != hash(name) {
            return false; // the host is on another stage
        }
        let n = u16::from_le_bytes([body[4], body[5]]) as usize;
        let f = |p: usize| f32::from_le_bytes([body[p], body[p + 1], body[p + 2], body[p + 3]]);
        self.target.clear();
        let mut p = 6;
        for _ in 0..n {
            if p + ENTRY > body.len() {
                break;
            }
            let key = (body[p], u16::from_le_bytes([body[p + 1], body[p + 2]]));
            self.target.insert(key, Seen { x: f(p + 3), y: f(p + 7), sx: f(p + 11), vx: f(p + 15), vy: f(p + 19) });
            p += ENTRY;
        }
        true
    }
}

/// Bring a pool fish into play, as the game's spawn does (0x41e370).
fn bring_in(stage: Obj, spawner: Obj, fish: Obj) {
    // SAFETY: the game's own virtuals, as its spawn calls them.
    unsafe {
        std::mem::transmute::<usize, Revive>(game::virtual_fn(fish, FISH_REVIVE))(fish);
        let layer: i32 = field(spawner, SPAWNER_LAYER);
        std::mem::transmute::<usize, AddFish>(game::virtual_fn(stage, STAGE_ADD_FISH))(stage, fish, layer);
        std::mem::transmute::<usize, Revive>(game::virtual_fn(fish, FISH_STARTED))(fish);
    }
}

/// The host: a player ate (spawner, slot); drop it from play.
pub fn eaten_elsewhere(spawner: usize, slot: usize) {
    let stage = game::stage();
    if stage.is_null() {
        return;
    }
    if let Some((_, pool)) = pools(stage).get(spawner)
        && let Some(&fish) = pool.get(slot)
        && alive(fish)
    {
        // SAFETY: the fish's in-play byte; the stage drops it next frame.
        unsafe { *((fish as *mut u8).add(FISH_ALIVE)) = 0 };
        log!("sea: fish {spawner}.{slot} was eaten by another player");
    }
}

/// Any fish of the stage's pools (a stand-in where the game wants some fish).
pub fn any_fish(stage: Obj) -> Option<Obj> {
    if stage.is_null() {
        return None;
    }
    pools(stage).into_iter().flat_map(|(_, p)| p).next()
}
