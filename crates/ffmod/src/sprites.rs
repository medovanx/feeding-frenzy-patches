//! The fish sprites and the game's bitmap fonts, as GDI bitmaps the overlay draws with.

use crate::{archive, log};
use std::collections::HashMap;
use std::sync::Mutex;
use windows_sys::Win32::Graphics::Gdi::*;

/// A colour, as GDI's COLORREF: 0x00BBGGRR.
pub type Color = u32;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub fn red(c: Color) -> u8 {
    c as u8
}
pub fn green(c: Color) -> u8 {
    (c >> 8) as u8
}
pub fn blue(c: Color) -> u8 {
    (c >> 16) as u8
}

/// One frame: two 32-bit premultiplied BGRA DIBs (as drawn, and flipped left-right).
#[derive(Clone, Copy)]
pub struct Frame {
    pub bmp: usize,
    pub mirrored: usize,
    pub w: i32,
    pub h: i32,
}

/// A 32-bit top-down DIB; its pixels.
fn make_dib(w: i32, h: i32) -> Option<(usize, *mut u32)> {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    let mut bits = std::ptr::null_mut();
    // SAFETY: a plain DIB section.
    let bmp =
        unsafe { CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0) };
    if bmp.is_null() || bits.is_null() { None } else { Some((bmp as usize, bits as *mut u32)) }
}

fn decode(data: &[u8]) -> Option<image::RgbaImage> {
    image::load_from_memory(data).ok().map(|i| i.to_rgba8())
}

/// A frame is a colour JPEG ("swim_cycle.N.jpg") and a grey mask ("_swim_cycle.N.png")
/// whose brightness is the opacity, as the game draws them.
fn make_frame(jpg: &[u8], mask: Option<&[u8]>) -> Option<Frame> {
    let col = decode(jpg)?;
    let (w, h) = (col.width() as i32, col.height() as i32);
    let msk = mask.and_then(decode).filter(|m| m.width() == col.width() && m.height() == col.height());
    let (bmp, d) = make_dib(w, h)?;
    let (mirrored, m) = make_dib(w, h)?;
    let n = (w * h) as usize;
    // SAFETY: both DIBs hold w * h pixels.
    let (d, m) = unsafe { (std::slice::from_raw_parts_mut(d, n), std::slice::from_raw_parts_mut(m, n)) };
    for (i, p) in col.pixels().enumerate() {
        let a = match &msk {
            Some(mk) => mk.as_raw()[i * 4 + 1] as u32,
            None => p[3] as u32,
        };
        let (r, g, b) = (p[0] as u32 * a / 255, p[1] as u32 * a / 255, p[2] as u32 * a / 255);
        d[i] = a << 24 | r << 16 | g << 8 | b;
    }
    for y in 0..h as usize {
        for x in 0..w as usize {
            m[y * w as usize + x] = d[y * w as usize + (w as usize - 1 - x)];
        }
    }
    Some(Frame { bmp, mirrored, w, h })
}

/// "..._swim_cycle.12.png" -> 12
fn frame_number(name: &str) -> i32 {
    let Some(dot) = name.rfind('.') else { return 0 };
    let Some(prev) = name[..dot].rfind('.') else { return 0 };
    name[prev + 1..dot].parse().unwrap_or(0)
}

struct Sets {
    ready: HashMap<String, Vec<Frame>>,
    loading: HashMap<String, bool>,
}

static SETS: Mutex<Option<Sets>> = Mutex::new(None);

fn load(key: String) {
    let (anim_path, set) = key.split_once('|').unwrap();
    let mut colours: Vec<String> = archive::list(&format!("{anim_path}{set}/"))
        .into_iter()
        .filter(|n| {
            let base = &n[n.rfind('/').map_or(0, |s| s + 1)..];
            base.len() > 4 && !base.starts_with('_') && (base.ends_with(".jpg") || base.ends_with(".png"))
        })
        .collect();
    colours.sort_by_key(|n| frame_number(n));
    let mut frames = Vec::new();
    for n in &colours {
        let slash = n.rfind('/').unwrap();
        let mask_name = format!("{}_{}.png", &n[..slash + 1], &n[slash + 1..n.len() - 4]);
        let Some(jpg) = archive::read(n) else { continue };
        let mask = archive::read(&mask_name);
        if let Some(f) = make_frame(&jpg, mask.as_deref()) {
            frames.push(f);
        }
    }
    log!("sprites: {anim_path}{set} -> {} frames", frames.len());
    SETS.lock().unwrap().as_mut().unwrap().ready.insert(key, frames);
}

/// One of a species' animations ("swim", "turn", "eat", "idle"), loaded on first use in
/// the background. None while loading.
pub fn anim(anim_path: &str, set: &str) -> Option<Vec<Frame>> {
    let key = format!("{anim_path}|{set}");
    let mut g = SETS.lock().unwrap();
    let sets = g.get_or_insert_with(|| Sets { ready: HashMap::new(), loading: HashMap::new() });
    if let Some(f) = sets.ready.get(&key) {
        return Some(f.clone());
    }
    if !sets.loading.get(&key).copied().unwrap_or(false) {
        sets.loading.insert(key.clone(), true);
        std::thread::spawn(move || load(key));
    }
    None
}

/// Recolour one pixel (straight alpha) towards tint, keeping its light and shade: the
/// fish's markings and eye stay, its colours become shades of the tint. Like a paint
/// program's Colorize: the pixel's brightness picks a shade of the tint (dark -> black,
/// middle -> the tint, bright -> white); a little of the original stays.
pub fn colorize(r: &mut u8, g: &mut u8, b: &mut u8, tint: Color) {
    let l = (0.299 * *r as f32 + 0.587 * *g as f32 + 0.114 * *b as f32) / 255.0;
    const KEEP: f32 = 0.2;
    let ch = |c: &mut u8, t: f32| {
        let v = if l < 0.5 { t * 2.0 * l } else { t + (1.0 - t) * (2.0 * l - 1.0) };
        let out = (1.0 - KEEP) * v * 255.0 + KEEP * *c as f32;
        *c = if out < 0.0 {
            0
        } else if out > 255.0 {
            255
        } else {
            (out + 0.5) as u8
        };
    };
    ch(r, red(tint) as f32 / 255.0);
    ch(g, green(tint) as f32 / 255.0);
    ch(b, blue(tint) as f32 / 255.0);
}

fn dib_pixels(bmp: usize) -> Option<&'static [u32]> {
    let mut ds: DIBSECTION = unsafe { std::mem::zeroed() };
    // SAFETY: bmp is one of our DIB sections.
    let n =
        unsafe { GetObjectW(bmp as HGDIOBJ, std::mem::size_of::<DIBSECTION>() as i32, &mut ds as *mut _ as *mut _) };
    if n == 0 || ds.dsBm.bmBits.is_null() {
        return None;
    }
    let len = (ds.dsBm.bmWidth * ds.dsBm.bmHeight) as usize;
    // SAFETY: the DIB's pixels live as long as the bitmap (which is never freed).
    Some(unsafe { std::slice::from_raw_parts(ds.dsBm.bmBits as *const u32, len) })
}

fn tint_dib(src: usize, w: i32, h: i32, tint: Color) -> usize {
    let Some(s) = dib_pixels(src) else { return src };
    let Some((out, d)) = make_dib(w, h) else { return src };
    // SAFETY: the new DIB holds w * h pixels.
    let d = unsafe { std::slice::from_raw_parts_mut(d, (w * h) as usize) };
    for (o, &c) in d.iter_mut().zip(s) {
        let a = c >> 24;
        if a == 0 {
            *o = 0;
            continue;
        }
        // Premultiplied: undo it, recolour, premultiply again.
        let mut r = (((c >> 16) & 0xff) * 255 / a).min(255) as u8;
        let mut g = (((c >> 8) & 0xff) * 255 / a).min(255) as u8;
        let mut b = ((c & 0xff) * 255 / a).min(255) as u8;
        colorize(&mut r, &mut g, &mut b, tint);
        *o = a << 24 | (r as u32 * a / 255) << 16 | (g as u32 * a / 255) << 8 | (b as u32 * a / 255);
    }
    out
}

static TINTED: Mutex<Option<HashMap<(usize, Color), Frame>>> = Mutex::new(None);

/// A frame recoloured with colorize (made on first use, then kept).
pub fn tinted(f: Frame, tint: Color) -> Frame {
    let mut g = TINTED.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    *map.entry((f.bmp, tint)).or_insert_with(|| Frame {
        bmp: tint_dib(f.bmp, f.w, f.h, tint),
        mirrored: tint_dib(f.mirrored, f.w, f.h, tint),
        ..f
    })
}

#[allow(clippy::too_many_arguments)]
/// Draw a frame, scaled to w x h, centred on (cx, cy), see-through by `alpha`.
pub fn draw_frame(dc: HDC, f: &Frame, mirrored: bool, cx: i32, cy: i32, w: i32, h: i32, alpha: u8) {
    // SAFETY: plain GDI on the back surface's DC.
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let old = SelectObject(mem, (if mirrored { f.mirrored } else { f.bmp }) as HGDIOBJ);
        let bf = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        AlphaBlend(dc, cx - w / 2, cy - h / 2, w, h, mem, 0, 0, f.w, f.h, bf);
        SelectObject(mem, old);
        DeleteDC(mem);
    }
}

// ---- fonts ---------------------------------------------------------------------------

/// One of the game's bitmap fonts (an XML glyph table and a PNG of white letters).
pub struct Font {
    bmp: usize, // premultiplied BGRA
    pub height: i32,
    glyphs: [[i32; 5]; 256], // x, y, a, b, c
    w: i32,
    h: i32,
    pixels: Vec<u32>, // the letters as drawn (premultiplied)
    tinted: Mutex<Vec<(Color, usize)>>,
}

static FONTS: Mutex<Option<HashMap<String, Option<&'static Font>>>> = Mutex::new(None);

fn load_font_now(xml_path: &str) -> Option<Font> {
    let xml = saf::latin1(&archive::read(xml_path)?);
    let ip = xml.find("image=\"")? + 7;
    let img_path = &xml[ip..ip + xml[ip..].find('"')?];
    let png = decode(&archive::read(img_path)?)?;
    let num_after = |s: &str| -> i32 {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
        digits.parse().unwrap_or(0)
    };
    let height = xml.find("height=\"").map_or(20, |p| num_after(&xml[p + 8..]));
    let (w, h) = (png.width() as i32, png.height() as i32);
    let (bmp, d) = make_dib(w, h)?;
    // SAFETY: the DIB holds w * h pixels.
    let d = unsafe { std::slice::from_raw_parts_mut(d, (w * h) as usize) };
    for (o, p) in d.iter_mut().zip(png.pixels()) {
        let a = p[3] as u32;
        *o = a << 24 | (p[0] as u32 * a / 255) << 16 | (p[1] as u32 * a / 255) << 8 | (p[2] as u32 * a / 255);
    }
    let mut f = Font { bmp, height, glyphs: [[0; 5]; 256], w, h, pixels: d.to_vec(), tinted: Mutex::new(Vec::new()) };
    // Glyphs are packed row by row, each cell b+2 wide; rows are height+2 high.
    let (mut row, mut x) = (-1i32, 0i32);
    let mut pos = 0;
    while let Some(p) = xml[pos..].find('<').map(|p| pos + p) {
        let rest = &xml[p..];
        if rest.starts_with("<!--") {
            let row_at = rest.find("row");
            let end = rest.find("-->");
            if let (Some(r), Some(e)) = (row_at, end)
                && r < e
            {
                row += 1;
                x = 0;
                pos = p + 4;
                continue;
            }
        }
        if rest.starts_with("<glyph") && row >= 0 {
            let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
            let num = |k: &str| tag.find(&format!("{k}=\"")).map_or(0, |q| num_after(&tag[q + k.len() + 2..]));
            let (ch, a, b, c) = (num("char"), num("a"), num("b"), num("c"));
            if (0..256).contains(&ch) {
                f.glyphs[ch as usize] = [x, row * (f.height + 2), a, b, c];
            }
            x += b + 2;
        }
        pos = p + 1;
    }
    Some(f)
}

/// Loads on first use (fonts are small). None if missing.
pub fn font(xml_path: &str) -> Option<&'static Font> {
    let mut g = FONTS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    *map.entry(xml_path.to_string()).or_insert_with(|| load_font_now(xml_path).map(|f| &*Box::leak(Box::new(f))))
}

/// Width in pixels of s.
pub fn text_width(f: &Font, s: &str) -> i32 {
    saf::to_latin1(s).iter().map(|&c| f.glyphs[c as usize][2] + f.glyphs[c as usize][3] + f.glyphs[c as usize][4]).sum()
}

/// Draw s with its top-left at (x, y), tinted by tint (white = as drawn).
pub fn draw_string(dc: HDC, f: &Font, x: i32, y: i32, s: &str, tint: Color, alpha: u8) {
    let mut bmp = f.bmp;
    if tint != rgb(255, 255, 255) {
        let mut t = f.tinted.lock().unwrap();
        bmp = match t.iter().find(|(c, _)| *c == tint) {
            Some(&(_, b)) => b,
            None => {
                let Some((b, d)) = make_dib(f.w, f.h) else { return };
                // SAFETY: the DIB holds w * h pixels.
                let d = unsafe { std::slice::from_raw_parts_mut(d, (f.w * f.h) as usize) };
                let (tr, tg, tb) = (red(tint) as u32, green(tint) as u32, blue(tint) as u32);
                for (o, &c) in d.iter_mut().zip(&f.pixels) {
                    *o = (c & 0xff00_0000)
                        | (((c >> 16) & 0xff) * tr / 255) << 16
                        | (((c >> 8) & 0xff) * tg / 255) << 8
                        | ((c & 0xff) * tb / 255);
                }
                t.push((tint, b));
                b
            }
        };
    }
    // SAFETY: plain GDI on the back surface's DC.
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let old = SelectObject(mem, bmp as HGDIOBJ);
        let bf = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let mut pen = x;
        for &ch in &saf::to_latin1(s) {
            let [gx, gy, a, b, c] = f.glyphs[ch as usize];
            if b > 0 && ch != b' ' {
                AlphaBlend(dc, pen + a - 1, y, b + 2, f.height + 2, mem, gx, gy, b + 2, f.height + 2, bf);
            }
            pen += a + b + c;
        }
        SelectObject(mem, old);
        DeleteDC(mem);
    }
}
