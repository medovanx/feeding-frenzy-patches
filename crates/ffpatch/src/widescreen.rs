//! Widescreen: the game draws 854 x 480 (16:9) instead of 640 x 480.
//!
//! The game keeps its screen size in one place and has one more 640 x 480 rectangle that
//! marks out the play area for the mouse; both are patched in the exe. Everything else is
//! in the archive:
//!
//! - Stages whose world is 800 x 600 are scaled up as a whole by 854/800 (their backdrop
//!   art, the props on it, the bubble streams and the world size), so the world is as wide
//!   as the screen. Nothing is stretched out of shape. Stages of 1280 x 960 are already
//!   wider than the screen.
//! - The menu scene is the SunkenTreasure ocean, of which the old 640 x 480 menu
//!   background is a crop; it now shows that ocean across the whole width.
//! - Screens laid out for 640 pixels (menus, pop-ups, the HUD) are moved to the middle of
//!   the wider screen.

use regex::{Captures, Regex};
use saf::Archive;

pub const WIDTH: i64 = 854;
pub const OLD_WIDTH: i64 = 640;
pub const SHIFT: i64 = (WIDTH - OLD_WIDTH) / 2; // 107
pub const SCALE: f64 = WIDTH as f64 / 800.0;

enum Val {
    I(u32),
    F(f32),
}

fn bytes(v: &Val) -> [u8; 4] {
    match v {
        Val::I(i) => i.to_le_bytes(),
        Val::F(f) => f.to_le_bytes(),
    }
}

/// (file offset, value expected there, value to write)
fn exe_patches() -> Vec<(usize, Val, Val)> {
    let w = WIDTH as f32;
    let s = SHIFT as f32;
    vec![
        // Settings constructor: screen width 640 -> 854.
        (0x2B8F3, Val::I(640), Val::I(WIDTH as u32)),
        // The play area for the mouse: 640.0 -> 854.0 (otherwise leaving it pauses the game).
        (0x30508, Val::F(640.0), Val::F(w)),
        // The screen's middle, 320.0 -> 427.0: the camera aims a stage's middle here, the
        // stage messages are centred on it, and fish starting right of it swim left.
        (0x9E570, Val::F(320.0), Val::F(w / 2.0)),
        // The player fish keeps the screen size for the camera that follows it: 640.0 -> 854.0.
        (0xA7540, Val::F(640.0), Val::F(w)),
        // The HUD's meters are placed by code, not by gamehud.xml: move them with the rest of the HUD.
        (0xA6824, Val::F(73.0), Val::F(73.0 + s)),   // growth markers
        (0xA68F4, Val::F(79.0), Val::F(79.0 + s)),   // growth meter
        (0xA68DC, Val::F(435.0), Val::F(435.0 + s)), // ability meter
        // The logo the game draws over its screens is placed by code at x 320 (it slides in
        // from 320,-80 to 320,50, and sits at 320,158 or 320,150 on some screens).
        (0x31060, Val::F(320.0), Val::F(w / 2.0)),
        (0x310FF, Val::F(320.0), Val::F(w / 2.0)),
        (0x2CBCC, Val::F(320.0), Val::F(w / 2.0)),
        (0x2CDBC, Val::F(320.0), Val::F(w / 2.0)),
        // Where a stage's fixed props go when their file gives no position: the middle of the screen.
        (0x25D41, Val::F(320.0), Val::F(w / 2.0)),
    ]
}

const WIDE_BACKDROPS: [&str; 5] = ["DeepSea", "LostCity", "PotteryCave", "StarFish", "SunkenTreasure"];

/// The menu background is SunkenTreasure/bgImg.jpg cropped at (156, 20).
const MENU_CROP: (f64, f64) = (156.0, 20.0);

pub const SCREENS: [&str; 23] = [
    "mainmenu",
    "credits",
    "gameover",
    "gameovercontinue",
    "gamewon",
    "highscore",
    "highscoreentry",
    "loadscreen",
    "maplayout",
    "optionscreen",
    "pausescreen",
    "ssunlock",
    "stagechooser",
    "missingadpcm",
    "missingbothcodecs",
    "missingmp3",
    "onlinescreen",
    "onlinerooms",
    "onlinelobbyhost",
    "onlinelobbyhostsaved",
    "onlinelobbyguest",
    "onlinelobbyready",
    "onlineprofile",
];
pub const HUD_WIDE: &str = "resources/hud/hudBgWide.png";

pub fn patch_exe(mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    for (offset, old, new) in exe_patches() {
        if data.get(offset..offset + 4) != Some(&bytes(&old)[..]) {
            return Err(format!("FeedingFrenzy.exe is not the version this patch expects (offset {offset:#x})"));
        }
        data[offset..offset + 4].copy_from_slice(&bytes(&new));
    }
    Ok(data)
}

/// A number as the layouts write them: up to 4 decimals, no trailing zeros.
pub fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn attr(tag: &str, name: &str) -> Option<f64> {
    let re = Regex::new(&format!(r#"\b{name}\s*=\s*"(-?[\d.]+)""#)).unwrap();
    re.captures(tag).and_then(|c| c[1].parse().ok())
}

fn set(tag: &str, name: &str, value: f64) -> String {
    if Regex::new(&format!(r#"\b{name}\s*=\s*""#)).unwrap().is_match(tag) {
        let re = Regex::new(&format!(r#"(\b{name}\s*=\s*")-?[\d.]+(")"#)).unwrap();
        return re.replace_all(tag, |c: &Captures| format!("{}{}{}", &c[1], num(value), &c[2])).into_owned();
    }
    let end = if tag.trim_end().ends_with("/>") { tag.rfind("/>").unwrap() } else { tag.rfind('>').unwrap() };
    format!("{} {name}=\"{}\" {}", tag[..end].trim_end(), num(value), &tag[end..])
}

/// Apply f(x, y, sx, sy) -> (x, y, sx, sy) to every image and particle system.
pub fn transform_layout(xml: &str, f: impl Fn(f64, f64, f64, f64) -> (f64, f64, f64, f64)) -> String {
    let re = Regex::new(r#"<(?:image|particleSystem)\b(?:[^>"]|"[^"]*")*>"#).unwrap();
    re.replace_all(xml, |c: &Captures| {
        let tag = &c[0];
        let x = attr(tag, "x").unwrap_or(0.0);
        let y = attr(tag, "y").unwrap_or(0.0);
        let sx = attr(tag, "scaleX").unwrap_or(1.0);
        let sy = attr(tag, "scaleY").unwrap_or(1.0);
        let is_image = tag.trim_start_matches('<').starts_with("image");
        let (nx, ny, nsx, nsy) = f(x, y, sx, sy);
        let mut tag = set(tag, "x", nx);
        tag = set(&tag, "y", ny);
        if is_image {
            tag = set(&tag, "scaleX", nsx);
            tag = set(&tag, "scaleY", nsy);
        }
        tag
    })
    .into_owned()
}

pub fn scale_layout(xml: &str, k: f64) -> String {
    transform_layout(xml, |x, y, sx, sy| (x * k, y * k, sx * k, sy * k))
}

const PLACED: [&str; 8] =
    ["image", "group", "text", "imageButton", "textButton", "particleSystem", "checkButton", "slider"];

/// Move a 640-wide screen right by dx.
///
/// Every element placed directly on the screen gets dx added to its x (children of a group
/// are placed relative to the group, so they move with it). Includes are left alone: the
/// included file is shifted on its own, so nothing moves twice.
pub fn shift_screen(xml: &str, dx: f64) -> String {
    let re = Regex::new(r#"(?s)<!--.*?-->|<(/?)(\w+)\b(?:[^>"]|"[^"]*")*?(/?)>"#).unwrap();
    let mut out = String::new();
    let mut depth = 0;
    let mut pos = 0;
    for c in re.captures_iter(xml) {
        let m = c.get(0).unwrap();
        out.push_str(&xml[pos..m.start()]);
        pos = m.end();
        let tag = m.as_str();
        if tag.starts_with("<!--") {
            out.push_str(tag);
            continue;
        }
        let closing = !c[1].is_empty();
        let name = &c[2];
        let selfclosing = !c[3].is_empty();
        if closing {
            depth -= 1;
            out.push_str(tag);
            continue;
        }
        if depth == 1 && PLACED.contains(&name) {
            let x = attr(tag, "x").unwrap_or(0.0);
            out.push_str(&set(tag, "x", x + dx));
        } else {
            out.push_str(tag);
        }
        if !selfclosing {
            depth += 1;
        }
    }
    out.push_str(&xml[pos..]);
    out
}

pub fn patch_archive(archive: &mut Archive) -> Result<(), String> {
    // 800 x 600 worlds -> 854 x 641.
    for name in WIDE_BACKDROPS {
        for layer in ["bgLayout", "mgLayout", "fgLayout"] {
            let path = format!("resources/backdrops/{name}/{layer}.xml");
            if archive.has(&path) {
                let t = scale_layout(&archive.text(&path)?, SCALE);
                archive.put_text(&path, &t);
            }
        }
    }
    for e in &mut archive.entries {
        if !(e.name.starts_with("config/stages/") && e.name.ends_with("/stage.xml")) {
            continue;
        }
        let text = saf::latin1(&e.data);
        if text.contains(r#"stageWidth="800""#) && text.contains(r#"stageHeight="600""#) {
            let text = text
                .replace(r#"stageWidth="800""#, &format!(r#"stageWidth="{WIDTH}""#))
                .replace(r#"stageHeight="600""#, &format!(r#"stageHeight="{}""#, (600.0 * SCALE).round_ties_even()));
            e.data = saf::to_latin1(&text);
        }
    }

    // The menu scene: the SunkenTreasure ocean, scaled like the stages, its props kept on the same rocks.
    let stage = "config/stages/menustage/stage.xml";
    let t = archive.text(stage)?.replace(r#"stageWidth="640""#, &format!(r#"stageWidth="{WIDTH}""#));
    archive.put_text(stage, &t);
    let (cx, cy) = MENU_CROP;
    let top = (cy * SCALE).round_ties_even(); // keep the old view's top edge
    let bg = "config/stages/menustage/bglayout.xml";
    let t = archive.text(bg)?.replace(
        r#"file="resources\menus\mainBg.jpg" scaleX="1" scaleY="1""#,
        &format!(
            r#"file="resources/backdrops/SunkenTreasure/bgImg.jpg" x="0" y="{}" scaleX="{}" scaleY="{}""#,
            -top,
            num(SCALE),
            num(SCALE)
        ),
    );
    archive.put_text(bg, &t);
    for layer in ["mglayout", "fglayout"] {
        let path = format!("config/stages/menustage/{layer}.xml");
        let t = transform_layout(&archive.text(&path)?, |x, y, sx, sy| {
            ((x + cx) * SCALE, (y + cy) * SCALE - top, sx * SCALE, sy * SCALE)
        });
        archive.put_text(&path, &t);
    }

    // 640-wide screens to the middle. The stage start and end screens include a shared
    // base screen; only the screen that includes it is moved, so nothing moves twice.
    let mut screens: Vec<String> = SCREENS.iter().map(|n| format!("config/{n}.xml")).collect();
    screens.push("config/stages/stagestartbase.xml".into());
    screens.push("config/stages/stagecompletebase.xml".into());
    for e in &archive.entries {
        if e.name.starts_with("config/stages/")
            && (e.name.ends_with("/startscreen.xml") || e.name.ends_with("/completescreen.xml"))
        {
            screens.push(e.name.clone());
        }
    }
    for path in screens {
        if archive.has(&path) {
            let t = shift_screen(&archive.text(&path)?, SHIFT as f64);
            archive.put_text(&path, &t);
        }
    }

    // The HUD: its bar widened with its own pattern, everything on it to the middle.
    let wide = widen_hud(archive.get("resources/hud/hudbg.jpg")?)?;
    archive.put(HUD_WIDE, wide);
    let hud = "config/gamehud.xml";
    let text = shift_screen(&archive.text(hud)?, SHIFT as f64);
    let re = Regex::new(r#"<image name="bg" file="resources\\hud\\hudBg\.jpg"[^>]*/>"#).unwrap();
    if re.find_iter(&text).count() != 1 {
        return Err("gamehud.xml is not the version this patch expects".into());
    }
    let text = re.replace(&text, format!(r#"<image name="bg" file="{HUD_WIDE}" x="0" y="0" />"#).as_str()).into_owned();
    archive.put_text(hud, &text);
    Ok(())
}

fn median3(v: &mut [[f64; 3]], c: usize) -> f64 {
    let mut col: Vec<f64> = v.iter().map(|p| p[c]).collect();
    col.sort_by(|a, b| a.total_cmp(b));
    let n = col.len();
    if n % 2 == 1 { col[n / 2] } else { (col[n / 2 - 1] + col[n / 2]) / 2.0 }
}

/// The HUD bar, 107 pixels wider on each side, continued with its own pattern.
///
/// The bar's background is a soft diamond pattern that repeats every 79 pixels. One clean
/// repeat is rebuilt from the bar itself (for each pixel, the median of that pixel in every
/// repeat that has no label or meter over it), laid out on both sides, and the original
/// faded into it over a few pixels.
pub fn widen_hud(jpg: &[u8]) -> Result<Vec<u8>, String> {
    let im = image::load_from_memory(jpg).map_err(|e| e.to_string())?.to_rgb8();
    let (w, h) = (im.width() as usize, im.height() as usize);
    let a: Vec<[f64; 3]> = im.pixels().map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).collect();
    let (period, fade) = (79usize, 24.0);
    let shift = SHIFT as usize;
    let lum: Vec<f64> = a.iter().map(|p| (p[0] + p[1] + p[2]) / 3.0).collect();
    let pattern: Vec<bool> = a
        .iter()
        .zip(&lum)
        .map(|(p, &l)| l > 60.0 && p[1] > p[0] + 15.0 && !(p[0] > 150.0 && p[1] > 150.0 && p[2] < 140.0))
        .collect();
    // Anything near a pixel that is not the pattern (a 9 x 9 max filter, edges repeated).
    let mut clean = vec![true; w * h];
    for y in 0..h {
        for x in 0..w {
            'near: for dy in -4i64..=4 {
                for dx in -4i64..=4 {
                    let yy = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
                    let xx = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
                    if !pattern[yy * w + xx] {
                        clean[y * w + x] = false;
                        break 'near;
                    }
                }
            }
        }
    }
    let border: Vec<bool> =
        (0..h).map(|y| (0..w).filter(|&x| lum[y * w + x] < 60.0).count() as f64 / w as f64 > 0.9).collect();
    let mut tile: Vec<Option<[f64; 3]>> = vec![None; h * period];
    for ph in 0..period {
        let cols: Vec<usize> = (ph..w).step_by(period).collect();
        for y in 0..h {
            let mut sel: Vec<[f64; 3]> = if border[y] {
                cols.iter().map(|&c| a[y * w + c]).collect()
            } else {
                cols.iter().filter(|&&c| clean[y * w + c]).map(|&c| a[y * w + c]).collect()
            };
            if border[y] || sel.len() >= 4 {
                tile[y * period + ph] = Some([median3(&mut sel, 0), median3(&mut sel, 1), median3(&mut sel, 2)]);
            }
        }
    }
    let mut full = vec![[0f64; 3]; h * period];
    for ph in 0..period {
        let known: Vec<usize> = (0..h).filter(|&y| tile[y * period + ph].is_some()).collect();
        for y in 0..h {
            full[y * period + ph] = match tile[y * period + ph] {
                Some(v) => v,
                None => {
                    let lo = known.iter().rev().find(|&&k| k < y).copied();
                    let hi = known.iter().find(|&&k| k > y).copied();
                    let at = |k: usize| tile[k * period + ph].unwrap();
                    match (lo, hi) {
                        (Some(l), Some(u)) => {
                            let t = (y - l) as f64 / (u - l) as f64;
                            let (p, q) = (at(l), at(u));
                            [p[0] * (1.0 - t) + q[0] * t, p[1] * (1.0 - t) + q[1] * t, p[2] * (1.0 - t) + q[2] * t]
                        }
                        (Some(l), None) => at(l),
                        (None, Some(u)) => at(u),
                        (None, None) => [0.0; 3],
                    }
                }
            };
        }
    }
    let ow = w + 2 * shift;
    let mut out = vec![[0f64; 3]; h * ow];
    for y in 0..h {
        for x in 0..ow {
            out[y * ow + x] = full[y * period + (x as i64 - shift as i64).rem_euclid(period as i64) as usize];
        }
    }
    for x in 0..w {
        let k = 1f64.min((x + 1) as f64 / fade).min((w - x) as f64 / fade);
        for y in 0..h {
            let o = &mut out[y * ow + shift + x];
            let p = a[y * w + x];
            for c in 0..3 {
                o[c] = p[c] * k + o[c] * (1.0 - k);
            }
        }
    }
    let mut img = image::RgbaImage::new(ow as u32, h as u32);
    for (i, p) in img.pixels_mut().enumerate() {
        let v = out[i];
        let b = |f: f64| f.round_ties_even().clamp(0.0, 255.0) as u8;
        *p = image::Rgba([b(v[0]), b(v[1]), b(v[2]), 255]);
    }
    // An RGB PNG, as the game expects for the bar.
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    let mut buf = std::io::Cursor::new(Vec::new());
    rgb.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(buf.into_inner())
}
