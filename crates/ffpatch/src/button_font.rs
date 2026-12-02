//! The two letters the button font lacks, so the room's Ready and Cancel buttons are lettered
//! like every other button. The font (`resources/hud/buttonFont`) only has the letters the
//! game's own buttons use; it has no l and no y. Both are cut from its own letters: the l is
//! the k's stem with its arm taken off, and the y is the v with its right stroke run on down
//! into a tail. They go into the free space at the end of the font image's last row.

use crate::img::png_rgba;
use image::{Rgba, RgbaImage};
use saf::Archive;

const PNG: &str = "resources/hud/buttonfont.png";
const XML: &str = "resources/hud/buttonfont.xml";
/// Each row of the font image is this tall; a glyph's cell is its width plus one pixel each side.
const ROW: u32 = 31;

struct Glyph {
    ch: u32,
    width: u32,
    x: u32,
    y: u32,
}

/// The glyphs in the order the game packs them: left to right, a new row when the next
/// would not fit the image's width.
fn layout(xml: &str, image_width: u32) -> Result<(Vec<Glyph>, (u32, u32)), String> {
    let attr = |line: &str, name: &str| -> Option<u32> {
        let at = line.find(&format!(" {name}=\""))? + name.len() + 3;
        line[at..].split('"').next()?.parse().ok()
    };
    let (mut x, mut y) = (0, 0);
    let mut out = Vec::new();
    for line in xml.lines().filter(|l| l.contains("<glyph ")) {
        let (Some(ch), Some(width)) = (attr(line, "char"), attr(line, "b")) else {
            return Err(format!("buttonFont.xml: cannot read {line:?}"));
        };
        if x + width + 2 > image_width {
            x = 0;
            y += ROW;
        }
        out.push(Glyph { ch, width, x, y });
        x += width + 2;
    }
    Ok((out, (x, y)))
}

pub fn add_letters(archive: &mut Archive) -> Result<(), String> {
    let xml = archive.text(XML)?;
    if xml.contains("char=\"108\"") || xml.contains("char=\"121\"") {
        return Ok(()); // the game has them already
    }
    let mut im = image::load_from_memory(archive.get(PNG)?).map_err(|e| e.to_string())?.to_rgba8();
    let (glyphs, (end_x, end_y)) = layout(&xml, im.width())?;
    let cell = |c: char| glyphs.iter().find(|g| g.ch == c as u32).ok_or(format!("buttonFont has no {c}"));
    let (k, v) = (cell('k')?, cell('v')?);
    let ink = *im.pixels().find(|p| p[3] == 255).ok_or("buttonFont.png is empty")?;
    let alpha = |im: &RgbaImage, g: &Glyph, i: u32, j: u32| im.get_pixel(g.x + i, g.y + j)[3];

    // l (5 wide): the k's first six columns, without the arm and the arm's foot.
    let mut l = vec![[0u8; 7]; ROW as usize];
    for (j, row) in l.iter_mut().enumerate().take(22) {
        let keep = if (9..20).contains(&j) { 4 } else { 6 };
        for (i, a) in row.iter_mut().enumerate().take(keep) {
            *a = alpha(&im, k, i as u32, j as u32);
        }
    }
    // y (10 wide): the v, and a tail under its point.
    let mut y = vec![[0u8; 12]; ROW as usize];
    for (j, row) in y.iter_mut().enumerate() {
        for (i, a) in row.iter_mut().enumerate().take(v.width as usize + 1) {
            *a = alpha(&im, v, i as u32, j as u32);
        }
    }
    let tail = [(22, "....###"), (23, "...###+"), (24, "..+##+"), (25, ".+##+"), (26, "###+"), (27, "##+")];
    for (j, row) in tail {
        for (i, c) in row.chars().enumerate() {
            y[j][i] = match c {
                '#' => 255,
                '+' => 110,
                _ => 0,
            };
        }
    }

    if end_x + 7 + 12 > im.width() || end_y + ROW > im.height() {
        return Err("buttonFont.png has no room for the l and y".into());
    }
    let mut put = |x0: u32, rows: &[&[u8]]| {
        for (j, row) in rows.iter().enumerate() {
            for (i, &a) in row.iter().enumerate() {
                im.put_pixel(x0 + i as u32, end_y + j as u32, Rgba([ink[0], ink[1], ink[2], a]));
            }
        }
    };
    put(end_x, &l.iter().map(|r| &r[..]).collect::<Vec<_>>());
    put(end_x + 7, &y.iter().map(|r| &r[..]).collect::<Vec<_>>());
    archive.put(PNG, png_rgba(&im));

    let nl = if xml.contains("\r\n") { "\r\n" } else { "\n" };
    let letters = format!(
        "   <glyph char=\"108\" a=\"1\" b=\"5\" c=\"1\" />{nl}   <glyph char=\"121\" a=\"0\" b=\"10\" c=\"0\" />{nl}</font>"
    );
    archive.put_text(XML, &xml.replacen("</font>", &letters, 1));
    Ok(())
}
