//! Players eating each other.

use super::*;

// In a room, a fish clearly bigger than another player's eats it when its mouth reaches
// it: the eater's game sees the bite (the other fish is a ghost there) and says so
// ("bite|victim|eater"); the victim's game then runs the game's own death for its fish
// (PlayerFish +0x148, 0x413100, as when a big fish eats it: no bite while invincible or
// shielded, else a life lost and a respawn), and the eater gets the points.
pub(crate) const BITE_SIZE: f32 = 1.2; // how much bigger the eater must be
pub(crate) const BITE_POINTS: i32 = 100;
pub(crate) const BITE_AGAIN_MS: u32 = 3000; // a player can be bitten again after this
pub(crate) type BeEatenFn = unsafe extern "thiscall" fn(Obj, Obj) -> u32;

/// A fish's size on screen: its art's size times its scale.
pub(crate) fn fish_size(species: i32, stage: &str, scale: f32) -> Option<(f32, f32)> {
    let swim = sprites::anim(&species_art(species, stage), "swim")?;
    let f = swim.first()?;
    Some((f.w as f32 * scale.abs(), f.h as f32 * scale.abs()))
}

pub(crate) fn check_bites() {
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
pub(crate) fn bitten_by(eater: i32) {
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
pub(crate) fn ate_player(victim: i32) {
    let k = game::keeper();
    if !k.is_null() {
        // SAFETY: the score keeper's score.
        unsafe { *k.add(1) += BITE_POINTS };
    }
    let name = net::roster().iter().find(|q| q.id == victim).map(|q| q.name.clone()).unwrap_or_default();
    log!("you ate {name}");
    toast(&format!("You ate {name}!"));
}
