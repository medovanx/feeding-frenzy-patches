//! Your fish's colour and species: the tint filter the game's own colour filter is given,
//! and another species' art and body for your fish (see crates/ffmod/src/lib.rs).

use super::*;

/// Fish species a player can be, as (shown name, the game's player fish config). 0 is the
/// stage's own fish. Saved in ffmod.ini, [online] species=.
pub(crate) const SPECIES: [(&str, &str); 8] = [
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
pub(crate) struct Body {
    pub(crate) anim_path: String,
    pub(crate) hot_spot: [f32; 4],
    pub(crate) collision: Option<[f32; 4]>,
    pub(crate) eat_finish: i32,
    pub(crate) unsafe_eat: (i32, i32),
}

pub(crate) fn floats(s: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

pub(crate) fn xml_attr(xml: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let a = xml.find(&key)? + key.len();
    Some(xml[a..a + xml[a..].find('"')?].to_string())
}

/// A species' body, read from its config the way the game reads it (0x417530), with the
/// game's defaults for what a config leaves out.
pub(crate) fn body(species: i32) -> Option<Body> {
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
pub(crate) fn species_art(species: i32, stage: &str) -> String {
    if species > 0
        && let Some(b) = body(species)
    {
        return b.anim_path;
    }
    archive::species_for_stage(stage)
}

// The game can recolour a player fish itself: an hsvOffset in its config makes a colour
// filter (0x448960) that the fish is given (virtual +0x1f0) before it loads its art
// (+0xe8, the animPath), and the filter's first virtual function recolours each pixel as
// the art loads. In an online room the player's fish is given such a filter with our own
// pixel function, which tints it the way the other players' games tint its ghost.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe extern "fastcall" fn tint_pixel(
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
pub(crate) fn tint_filter_vtable() -> *const usize {
    static VTABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VTABLE.get_or_init(|| Box::leak(Box::new([tint_pixel as *const () as usize])).as_ptr() as usize) as *const usize
}

pub(crate) unsafe extern "fastcall" fn set_anim_path_hook(fish: Obj, _edx: Obj, path: Str) {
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

pub(crate) unsafe extern "fastcall" fn set_hot_spot_hook(fish: Obj, _edx: Obj, rect: game::Rect4) {
    let rect = if fish == st().body_fish { game::Rect4(st().body.hot_spot) } else { rect };
    // SAFETY: the game's own setHotSpot.
    unsafe { std::mem::transmute::<usize, game::SetRectFn>(st().orig_set_hot_spot)(fish, rect) }
}

pub(crate) unsafe extern "fastcall" fn set_collision_hook(fish: Obj, _edx: Obj, rect: *mut u8) {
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

pub(crate) unsafe extern "fastcall" fn set_eat_finish_hook(fish: Obj, _edx: Obj, frame: i32) {
    let frame = if fish == st().body_fish { st().body.eat_finish } else { frame };
    // SAFETY: the game's own setEatFinishFrame.
    unsafe { std::mem::transmute::<usize, game::SetIntFn>(st().orig_set_eat_finish)(fish, frame) }
}

pub(crate) unsafe extern "fastcall" fn set_unsafe_eat_hook(fish: Obj, _edx: Obj, first: i32, last: i32) {
    let (first, last) = if fish == st().body_fish { st().body.unsafe_eat } else { (first, last) };
    // SAFETY: the game's own setUnsafeEatFrames.
    unsafe { std::mem::transmute::<usize, game::SetTwoIntsFn>(st().orig_set_unsafe_eat)(fish, first, last) }
}
