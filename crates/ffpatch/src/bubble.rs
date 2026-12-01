//! Draw the Online bubble for the main menu from the game's own bubble art.
//!
//! The labels on the menu bubbles were drawn by the game's artists in a typeface that
//! ships nowhere else, so the Online label is assembled from letters cut out of the
//! existing bubbles, in the player's copy of the game:
//!
//! ```text
//! O        the O of "Options"            (Game Options bubble)
//! n        the h of "High", its tall stem cut down to letter height and
//!          topped with the stem's own top serif
//! l        the stem of the h of "High"
//! i        the i of "Options"
//! e        the e of "Game"                (Game Options bubble)
//! ```
//!
//! The empty bubble is the Game Options bubble with its label painted out, so the letters
//! keep their size: every pixel the old label did not touch is the game's own, and the
//! hole is filled from the pixels around it. The glint the game paints over the "ns" of
//! Options is why the n and the e are not taken from there. `fftest bubble` rebuilds the
//! Game Options bubble this way and compares it with the game's file. Nothing from the
//! game is stored in this repo.

use crate::img::Img;
use saf::Archive;
use std::collections::HashMap;

pub const OPTIONS: &str = "resources/menus/mainoptions{}.png";
pub const HIGH_SCORES: &str = "resources/menus/mainhighscore{}.png";

/// Baselines of the source lines (bottom of the letters without descenders).
pub const BASE_GAME: i64 = 49; // "Game" in the Options bubble
pub const BASE_OPTIONS: i64 = 74; // "Options"
pub const BASE_HIGH: i64 = 48; // "High"

const GAP: i64 = 2; // pixels between letters, as in "Options"

pub fn path(template: &str, state: &str) -> String {
    template.replace("{}", state)
}

fn hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

/// Centre and radius of a bubble without glow (a normal state image).
pub fn bubble_geometry(img: &Img) -> (f64, f64, f64) {
    let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
    for y in 0..img.h {
        for x in 0..img.w {
            if img.at(x, y)[3] > 8.0 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    ((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0, (x1 - x0) as f64 / 2.0)
}

/// The ring (distance from the centre, rounded) of every pixel.
fn rings(w: usize, h: usize, cx: f64, cy: f64) -> Vec<i64> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            out.push(hypot(y as f64 - cy, x as f64 - cx).round_ties_even() as i64);
        }
    }
    out
}

/// numpy's percentile (linear).
fn percentile(sorted: &[f32], q: f64) -> f64 {
    let n = sorted.len();
    let idx = (n - 1) as f64 * q / 100.0;
    let lo = idx.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let t = idx - lo as f64;
    let (a, b) = (sorted[lo] as f64, sorted[hi] as f64);
    let d = b - a;
    if t >= 0.5 { b - d * (1.0 - t) } else { a + d * t }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// The bubble's colour at each distance from the centre, with the label left out.
pub fn ring_profile(img: &Img, cx: f64, cy: f64, radius: f64) -> Vec<[f64; 4]> {
    let ring = rings(img.w, img.h, cx, cy);
    let n = radius as usize + 1;
    let mut by_ring: Vec<Vec<[f32; 4]>> = vec![Vec::new(); n];
    for (i, &r) in ring.iter().enumerate() {
        if r >= 0 && (r as usize) < n {
            by_ring[r as usize].push(img.px[i]);
        }
    }
    let mut profile = vec![[0f32; 4]; n];
    for (r, px) in by_ring.iter().enumerate() {
        if px.is_empty() {
            continue;
        }
        let mut alpha: Vec<f32> = px.iter().map(|p| p[3]).collect();
        alpha.sort_by(|a, b| a.total_cmp(b));
        let limit = percentile(&alpha, 35.0);
        let calm: Vec<[f32; 4]> = px.iter().copied().filter(|p| (p[3] as f64) <= limit).collect();
        for c in 0..4 {
            profile[r][c] = median(calm.iter().map(|p| p[c]).collect());
        }
    }
    // Near the centre the label covers most of each ring; the tint there is flat.
    let flat = (radius * 0.8) as usize;
    for r in 0..flat {
        profile[r] = profile[flat];
    }
    let mut kernel: Vec<f64> = (-4..=4).map(|i| (-0.5 * (i as f64 / 2.0).powi(2)).exp()).collect();
    let sum: f64 = kernel.iter().sum();
    for k in &mut kernel {
        *k /= sum;
    }
    let padded: Vec<[f32; 4]> = (0..n + 8).map(|i| profile[(i as i64 - 4).clamp(0, n as i64 - 1) as usize]).collect();
    (0..n)
        .map(|i| {
            let mut out = [0f64; 4];
            for (c, o) in out.iter_mut().enumerate() {
                // np.convolve: the kernel reversed (it is symmetric) over the window.
                let mut s = 0.0;
                for j in 0..9 {
                    s += padded[i + j][c] as f64 * kernel[8 - j];
                }
                *o = s;
            }
            out
        })
        .collect()
}

/// np.roll on a w x h grid: the value that lands at (x, y) when shifted by (dx, dy).
fn rolled<T: Copy>(v: &[T], w: usize, h: usize, x: usize, y: usize, dy: i64, dx: i64) -> T {
    let sy = (y as i64 - dy).rem_euclid(h as i64) as usize;
    let sx = (x as i64 - dx).rem_euclid(w as i64) as usize;
    v[sy * w + sx]
}

/// 1 where a pixel is part of the label (letters, their dark edge and shadow), else 0.
///
/// A pixel belongs to the label when it differs from the bare bubble at its distance from
/// the centre by more than the bubble's own grain. The mask is hard on purpose: a letter is
/// then moved with every pixel that makes it up, shadow tail included, and put back
/// exactly as it was drawn.
fn ink(img: &Img, profile: &[[f64; 4]], cx: f64, cy: f64) -> Vec<f32> {
    let (w, h) = (img.w, img.h);
    let mut mask = vec![false; w * h];
    let mut dist = vec![0f64; w * h];
    for y in 0..h {
        for x in 0..w {
            let d = hypot(y as f64 - cy, x as f64 - cx);
            dist[y * w + x] = d;
            let r = (d.round_ties_even() as i64).clamp(0, profile.len() as i64 - 1) as usize;
            let p = img.at(x, y);
            let diff = (0..4).map(|c| (p[c] as f64 - profile[r][c]).abs()).fold(f64::MIN, f64::max);
            mask[y * w + x] = diff > 6.0;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut g = mask[y * w + x];
            for (dy, dx) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                g |= rolled(&mask, w, h, x, y, dy, dx);
            }
            // The rim's reflection is not part of any letter.
            if g && dist[y * w + x] < (profile.len() as f64 - 7.0) {
                out[y * w + x] = 1.0;
            }
        }
    }
    out
}

/// Label each letter's bright fill (8-connected), numbered in reading order.
fn fill_components(img: &Img) -> Vec<i32> {
    let (w, h) = (img.w, img.h);
    let fill: Vec<bool> = img.px.iter().map(|p| p[3] > 240.0 && (p[0] + p[1] + p[2]) / 3.0 > 120.0).collect();
    let mut labels = vec![0i32; w * h];
    let mut k = 0;
    for y in 0..h {
        for x in 0..w {
            if fill[y * w + x] && labels[y * w + x] == 0 {
                k += 1;
                labels[y * w + x] = k;
                let mut stack = vec![(y, x)];
                while let Some((py, px)) = stack.pop() {
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (qy, qx) = (py as i64 + dy, px as i64 + dx);
                            if qy < 0 || qx < 0 || qy >= h as i64 || qx >= w as i64 {
                                continue;
                            }
                            let q = qy as usize * w + qx as usize;
                            if fill[q] && labels[q] == 0 {
                                labels[q] = k;
                                stack.push((qy as usize, qx as usize));
                            }
                        }
                    }
                }
            }
        }
    }
    labels
}

/// Spread each label outwards so it owns its letter's dark edge and shadow.
fn grow(labels: &[i32], w: usize, h: usize, steps: usize) -> Vec<i32> {
    let mut out = labels.to_vec();
    for _ in 0..steps {
        let mut grown = out.clone();
        for (dy, dx) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
            for y in 0..h {
                for x in 0..w {
                    let s = rolled(&out, w, h, x, y, dy, dx);
                    if grown[y * w + x] == 0 && s > 0 {
                        grown[y * w + x] = s;
                    }
                }
            }
        }
        out = grown;
    }
    out
}

/// One bubble image, with its letters separated.
pub struct Source {
    pub img: Img,
    pub profile: Vec<[f64; 4]>,
    pub ink: Vec<f32>,
    pub fill: Vec<i32>,
    pub owner: Vec<i32>,
}

/// A cut-out letter: pixels, how much of each is letter, where its fill and baseline are.
#[derive(Clone)]
pub struct Glyph {
    pub pixels: Img,
    pub weight: Vec<f32>,
    pub ox: i64,
    pub oy: i64,
    pub fill_x0: i64,
    pub fill_x1: i64,
    pub baseline: i64,
}

impl Source {
    pub fn new(png: &[u8], normal_png: &[u8]) -> Result<Source, String> {
        // The normal and highlighted images have the same layout, but in the highlighted
        // one the glint joins neighbouring letters, so the letters are found in the normal
        // image and the pixels taken from the one asked for.
        let normal = Img::decode(normal_png)?;
        let img = Img::decode(png)?;
        let (cx, cy, r) = bubble_geometry(&normal);
        let profile = ring_profile(&img, cx, cy, r);
        let ink = ink(&img, &profile, cx, cy);
        let fill = fill_components(&normal);
        let owner = grow(&fill, normal.w, normal.h, 4);
        Ok(Source { img, profile, ink, fill, owner })
    }

    /// The fill component nearest to (x, y).
    pub fn letter_at(&self, x: i64, y: i64) -> i32 {
        let w = self.img.w;
        let mut best = (i64::MAX, 0);
        for (i, &k) in self.fill.iter().enumerate() {
            if k == 0 {
                continue;
            }
            let (px, py) = ((i % w) as i64, (i / w) as i64);
            let d = (px - x).pow(2) + (py - y).pow(2);
            if d < best.0 {
                best = (d, k);
            }
        }
        best.1
    }

    /// (pixels, weight, origin) of the given letters, cropped to them.
    fn cut(&self, ids: &[i32]) -> (Img, Vec<f32>, (i64, i64)) {
        let (w, h) = (self.img.w, self.img.h);
        let weight: Vec<f32> =
            (0..w * h).map(|i| if ids.contains(&self.owner[i]) { self.ink[i] } else { 0.0 }).collect();
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        for y in 0..h {
            for x in 0..w {
                if weight[y * w + x] > 0.02 {
                    x0 = x0.min(x);
                    x1 = x1.max(x + 1);
                    y0 = y0.min(y);
                    y1 = y1.max(y + 1);
                }
            }
        }
        let (cw, ch) = (x1 - x0, y1 - y0);
        let mut px = Img::new(cw, ch);
        let mut wt = vec![0f32; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                px.set(x, y, self.img.at(x0 + x, y0 + y));
                wt[y * cw + x] = weight[(y0 + y) * w + x0 + x];
            }
        }
        (px, wt, (x0 as i64, y0 as i64))
    }

    fn glyph(&self, ids: &[i32], baseline: i64) -> Glyph {
        let (pixels, weight, (ox, oy)) = self.cut(ids);
        let w = self.img.w;
        let xs = self.fill.iter().enumerate().filter(|(_, k)| ids.contains(k)).map(|(i, _)| (i % w) as i64);
        let (fx0, fx1) = xs.fold((i64::MAX, i64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        Glyph { pixels, weight, ox, oy, fill_x0: fx0, fill_x1: fx1, baseline }
    }
}

/// Make an l and an n out of the h of "High".
fn h_parts(src: &Source, h_id: i32) -> (Glyph, Glyph) {
    let (pixels, mut weight, (ox, oy)) = src.cut(&[h_id]);
    let (width, height) = (pixels.w, pixels.h);
    let fw = src.img.w;
    let fill = |x: usize, y: usize| src.fill[(oy as usize + y) * fw + ox as usize + x] == h_id;
    let row_has = |y: usize| (0..width).any(|x| fill(x, y));
    let rows: Vec<usize> = (0..height).filter(|&y| row_has(y)).collect();
    // Below "High" lies "Scores"; keep only the h's own edge and shadow (3 rows under it).
    for y in (rows.last().unwrap() + 4).min(height)..height {
        for x in 0..width {
            weight[y * width + x] = 0.0;
        }
    }
    let top = rows[0];
    let stem_r = (0..width).filter(|&x| (top..(top + 3).min(height)).any(|y| fill(x, y))).max().unwrap();
    let arch_top = (0..height).find(|&y| (stem_r + 2..width).any(|x| fill(x, y))).unwrap();
    let cols: Vec<usize> = (0..width).filter(|&x| (0..height).any(|y| fill(x, y))).collect();
    let (fx0, fx1) = (cols[0] as i64, *cols.last().unwrap() as i64);

    // l: the left stem. Above the shoulder take everything left of the arch; from the
    // shoulder down take only up to the stem's right edge, and give that edge the
    // stem's own dark outline, copied from below the shoulder.
    let mut lw = weight.clone();
    let shoulder_end = arch_top + 7;
    let zero = |v: &mut Vec<f32>, ys: std::ops::Range<usize>, xs: std::ops::Range<usize>| {
        for y in ys.start.min(height)..ys.end.min(height) {
            for x in xs.start.min(width)..xs.end.min(width) {
                v[y * width + x] = 0.0;
            }
        }
    };
    zero(&mut lw, 0..height, stem_r + 3..width);
    zero(&mut lw, arch_top - 1..shoulder_end, stem_r + 1..width);
    zero(&mut lw, height - 6..height, stem_r + 3..width);
    let edge_row = shoulder_end + 2;
    let mut lp = pixels.clone();
    for col in [stem_r + 1, stem_r + 2] {
        for y in arch_top - 1..shoulder_end.min(height) {
            lp.set(col, y, pixels.at(col, edge_row));
            lw[y * width + col] = weight[edge_row * width + col];
        }
    }
    // Space the l by its stem, not by the top serif that reaches out to the left.
    let stem_l = (0..width).filter(|&x| (top + 4..(arch_top + 8).min(height)).any(|y| fill(x, y))).min().unwrap();
    let l = Glyph {
        pixels: lp,
        weight: lw,
        ox,
        oy,
        fill_x0: ox + stem_l as i64,
        fill_x1: ox + stem_r as i64,
        baseline: BASE_HIGH,
    };

    // n: drop the ascender and put the stem's top (serif and outline) back at letter height.
    let drop = arch_top - top;
    let mut np = pixels.clone();
    let mut nw = weight.clone();
    let cap_rows = top + 3;
    let ncols = (stem_r + 2).min(width);
    for y in 0..height {
        for x in 0..ncols {
            np.set(x, y, [0.0; 4]);
            nw[y * width + x] = 0.0;
        }
    }
    for y in 0..cap_rows {
        if y + drop < height {
            for x in 0..ncols {
                np.set(x, y + drop, pixels.at(x, y));
                nw[(y + drop) * width + x] = weight[y * width + x];
            }
        }
    }
    for y in cap_rows + drop..height {
        for x in 0..ncols {
            np.set(x, y, pixels.at(x, y));
            nw[y * width + x] = weight[y * width + x];
        }
    }
    let nh = height - drop;
    let mut npx = Img::new(width, nh);
    npx.px.copy_from_slice(&np.px[drop * width..]);
    let n = Glyph {
        pixels: npx,
        weight: nw[drop * width..].to_vec(),
        ox,
        oy: oy + drop as i64,
        fill_x0: ox + fx0,
        fill_x1: ox + fx1,
        baseline: BASE_HIGH,
    };
    (l, n)
}

/// The letters the bubble tools use, from the Game Options and High Scores bubbles of
/// one state ("normal" or "high"). Where one letter has two sources the key names the
/// source word ("n:Options").
pub fn letters(options: &Source, high: &Source) -> HashMap<&'static str, Glyph> {
    let one = |src: &Source, x, y, base| src.glyph(&[src.letter_at(x, y)], base);
    let with_dot = |src: &Source, x, y, base, (y0, y1, x0, x1): (usize, usize, usize, usize)| {
        let stem = src.letter_at(x, y);
        let mut ids = vec![stem];
        let mut dots: Vec<i32> = Vec::new();
        for yy in y0..y1 {
            for xx in x0..x1 {
                let k = src.fill[yy * src.img.w + xx];
                if k != 0 && k != stem && !dots.contains(&k) {
                    dots.push(k);
                }
            }
        }
        dots.sort();
        ids.extend(dots);
        src.glyph(&ids, base)
    };
    let mut lib = HashMap::new();
    lib.insert("G", one(options, 31, 40, BASE_GAME));
    lib.insert("a", one(options, 41, 42, BASE_GAME));
    lib.insert("m", one(options, 55, 40, BASE_GAME));
    lib.insert("e", one(options, 68, 40, BASE_GAME));
    lib.insert("O", one(options, 22, 64, BASE_OPTIONS));
    lib.insert("p", one(options, 34, 66, BASE_OPTIONS));
    lib.insert("t", one(options, 43, 64, BASE_OPTIONS));
    lib.insert("i:Options", with_dot(options, 49, 66, BASE_OPTIONS, (50, 57, 46, 53)));
    lib.insert("o", one(options, 57, 66, BASE_OPTIONS));
    lib.insert("n:Options", one(options, 68, 66, BASE_OPTIONS));
    lib.insert("s", one(options, 77, 65, BASE_OPTIONS));
    let (l, n) = h_parts(high, high.letter_at(64, 35));
    lib.insert("l", l);
    lib.insert("n", n);
    lib
}

pub const ONLINE: [&str; 6] = ["O", "n", "l", "i:Options", "n", "e"];

/// Set the glyphs on `base`, centred on `centre_x`, on `baseline`; `gaps` between the
/// letters' fills (GAP each when None).
pub fn compose(base: &Img, glyphs: &[&Glyph], centre_x: f64, baseline: i64, gaps: Option<&[i64]>) -> Img {
    let widths: Vec<i64> = glyphs.iter().map(|g| g.fill_x1 - g.fill_x0 + 1).collect();
    let gaps: Vec<i64> = gaps.map(|g| g.to_vec()).unwrap_or_else(|| vec![GAP; glyphs.len() - 1]);
    let total = widths.iter().sum::<i64>() + gaps.iter().sum::<i64>();
    let mut pen = (centre_x - total as f64 / 2.0).round_ties_even() as i64;
    let mut out = base.clone();
    for (i, (g, w)) in glyphs.iter().zip(&widths).enumerate() {
        let x0 = g.ox + pen - g.fill_x0;
        let y0 = g.oy + baseline - g.baseline;
        for y in 0..g.pixels.h {
            for x in 0..g.pixels.w {
                let (ox, oy) = (x0 + x as i64, y0 + y as i64);
                if ox < 0 || oy < 0 || ox >= out.w as i64 || oy >= out.h as i64 {
                    continue;
                }
                let wgt = g.weight[y * g.pixels.w + x];
                let p = g.pixels.at(x, y);
                let r = out.at(ox as usize, oy as usize);
                let mut v = [0f32; 4];
                for c in 0..4 {
                    v[c] = p[c] * wgt + r[c] * (1.0 - wgt);
                }
                out.set(ox as usize, oy as usize, v);
            }
        }
        pen += w + gaps.get(i).copied().unwrap_or(0);
    }
    out
}

/// Fill the hole by spreading the colours around it inwards (no seam at its edge).
fn inpaint(img: &Img, hole: &[bool], start: &[[f32; 4]], rounds: usize) -> Img {
    let (w, h) = (img.w, img.h);
    let mut out = img.clone();
    for i in 0..w * h {
        if hole[i] {
            out.px[i] = start[i];
        }
    }
    let holes: Vec<usize> = (0..w * h).filter(|&i| hole[i]).collect();
    let mut next = vec![[0f32; 4]; holes.len()];
    for _ in 0..rounds {
        for (n, &i) in holes.iter().enumerate() {
            let (x, y) = (i % w, i / w);
            let a = rolled(&out.px, w, h, x, y, 1, 0);
            let b = rolled(&out.px, w, h, x, y, -1, 0);
            let c = rolled(&out.px, w, h, x, y, 0, 1);
            let d = rolled(&out.px, w, h, x, y, 0, -1);
            for k in 0..4 {
                next[n][k] = (((a[k] + b[k]) + c[k]) + d[k]) / 4.0;
            }
        }
        for (n, &i) in holes.iter().enumerate() {
            out.px[i] = next[n];
        }
    }
    out
}

/// The Game Options bubble with its label taken out.
///
/// Every pixel the label did not touch is kept exactly as the game has it, the glint
/// included. The pixels the label covered are filled by spreading the colours around them
/// inwards, so the bubble's shading and the glint carry on across the hole without a
/// seam. The new label is set above the glint, as it never has to lie over a letter.
pub struct Bubble {
    pub src: Source,
    pub empty: Img,
    pub cx: f64,
    pub cy: f64,
}

impl Bubble {
    pub fn new(archive: &Archive, state: &str) -> Result<Bubble, String> {
        let normal_png = archive.get(&path(OPTIONS, "normal"))?;
        let src = Source::new(archive.get(&path(OPTIONS, state))?, normal_png)?;
        let (w, h) = (src.img.w, src.img.h);
        let (cx, cy, _) = bubble_geometry(&Img::decode(normal_png)?);
        let last = src.profile.len() as i64 - 1;
        let start: Vec<[f32; 4]> = rings(w, h, cx, cy)
            .iter()
            .map(|&r| {
                let p = src.profile[r.clamp(0, last) as usize];
                [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
            })
            .collect();
        let hole: Vec<bool> =
            (0..w * h).map(|i| src.ink[i] * (if src.owner[i] > 0 { 1.0 } else { 0.0 }) > 0.5).collect();
        let empty = inpaint(&src.img, &hole, &start, 400);
        Ok(Bubble { src, empty, cx, cy })
    }
}

/// The two sources of letters for one state.
pub fn sources(archive: &Archive, state: &str) -> Result<(Source, Source), String> {
    let options = Source::new(archive.get(&path(OPTIONS, state))?, archive.get(&path(OPTIONS, "normal"))?)?;
    let high = Source::new(archive.get(&path(HIGH_SCORES, state))?, archive.get(&path(HIGH_SCORES, "normal"))?)?;
    Ok((options, high))
}

/// (normal, highlighted) PNGs of the Online bubble.
pub fn make(archive: &Archive) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut out = Vec::new();
    for state in ["normal", "high"] {
        let b = Bubble::new(archive, state)?;
        let (options, high) = sources(archive, state)?;
        let lib = letters(&options, &high);
        let word: Vec<&Glyph> = ONLINE.iter().map(|k| &lib[k]).collect();
        // One line, centred where the two-line labels are centred.
        let labelled = compose(&b.empty, &word, b.cx - 2.0, (b.cy + 7.0).round_ties_even() as i64, None);
        out.push(labelled.png());
    }
    let high = out.pop().unwrap();
    Ok((out.pop().unwrap(), high))
}
