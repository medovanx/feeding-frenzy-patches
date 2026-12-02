//! Online play: load ffmod.dll at start-up, and the online pop-ups.
//!
//! FeedingFrenzy.exe gets a few bytes of code in the unused space at the end of its code
//! section: they load ffmod.dll and then jump to the game's own entry point. The DLL does
//! the rest (see crates/ffmod).

use crate::img::{Gray, angle_in, in_ellipse, png_rgba, rounded_box};
use image::{Luma, Rgba, RgbaImage, imageops};
use saf::Archive;
use std::path::Path;

// Unused space at the end of .text (the section's data is 0x9d000 bytes, its code 0x9ca6e).
const STUB_RVA: u32 = 0x9DA70;
const STUB_FILE: usize = 0x9DA70;
const OLD_ENTRY_RVA: u32 = 0x63289;
const LOADLIBRARYA_IAT: u32 = 0x49E0A4;
const IMAGE_BASE: u32 = 0x400000;
const DLL_NAME: &[u8] = b"ffmod.dll\0";

pub const ONLINE_SCREEN: &str = "config/onlinescreen.xml";

// Where things sit inside the pop-up (457 x 394; the screens place it at 92, 50 and the
// widescreen patch moves it right by 107). crates/ffmod draws the room list and the
// players over these, so it uses the same numbers.
pub const ROW_X: i32 = 38;
pub const ROW_Y: i32 = 78;
pub const ROW_W: u32 = 380;
pub const ROW_H: u32 = 40;
pub const ROW_STEP: i32 = 44;
pub const ROWS: i32 = 5;
const ROW_NORMAL: &str = "resources/menus/onlineRowNormal.png";
const ROW_HIGH: &str = "resources/menus/onlineRowHigh.png";

// The Online screen's name box and fish colours (the DLL draws the name, the caret and
// the chosen colour's ring). Colour 0 is the fish as the game draws it; the others tint
// it. COLORS must match COLORS in crates/ffmod/src/lib.rs.
pub const NAME_X: i32 = 128;
pub const NAME_Y: i32 = 216;
pub const NAME_W: u32 = 270;
pub const NAME_H: u32 = 36;
const NAME_NORMAL: &str = "resources/menus/onlineNameNormal.png";
const NAME_HIGH: &str = "resources/menus/onlineNameHigh.png";
pub const SWATCH: u32 = 34;
pub const SWATCH_STEP: i32 = 40;
pub const SWATCH_Y: i32 = 262;
pub const COLORS: [Option<[u8; 3]>; 9] = [
    None,
    Some([235, 64, 52]),
    Some([255, 150, 40]),
    Some([250, 222, 60]),
    Some([90, 210, 80]),
    Some([40, 205, 200]),
    Some([60, 125, 255]),
    Some([165, 95, 240]),
    Some([255, 110, 190]),
];
// The species arrows either side of the fish preview (the DLL draws the fish at 379, 146
// and the species' name under it).
pub const ARROW: u32 = 30;
pub const ARROW_PREV_X: i32 = 322 - ARROW as i32 / 2;
pub const ARROW_NEXT_X: i32 = 436 - ARROW as i32 / 2;
pub const ARROW_Y: i32 = 146 - ARROW as i32 / 2;
pub const SWATCH_X: i32 = (457 - (COLORS.len() as i32 * SWATCH_STEP - (SWATCH_STEP - SWATCH as i32))) / 2;

fn button(img: &str, x: i32, y: i32, action: &str) -> String {
    format!(
        "\t\t<imageButton upImg=\"resources\\menus\\{img}Normal.png\" overImg=\"resources\\menus\\{img}High.png\" \
         x=\"{x}\" y=\"{y}\" action=\"{action}\" overSound=\"resources/sounds/mouseOver.wav\" \
         activeSound=\"resources/sounds/mouseDown.wav\" />\n"
    )
}

fn big(y: i32, label: &str, action: &str) -> String {
    format!(
        "\t\t<group x=\"88\" y=\"{y}\">\n\t{}\t\t\t<text string=\"{label}\" font=\"resources/HUD/buttonFont.xml\" \
         xAlign=\"center\" yAlign=\"top\" x=\"140\" y=\"30\" />\n\t\t</group>\n",
        button("genericButton", 70, 15, action)
    )
}

/// A small button (98 x 41) centred on cx, its label as the game places them.
fn small(cx: i32, y: i32, label: &str, action: &str) -> String {
    format!(
        "{}\t\t<text string=\"{label}\" font=\"resources/hud/buttonFont.xml\" xAlign=\"center\" x=\"{cx}\" y=\"{}\" />\n",
        button("smallgenericButton", cx - 49, y, action),
        y + 6
    )
}

fn info(x: i32, y: i32, text: &str) -> String {
    format!(
        "\t\t<text string=\"{text}\" font=\"resources/menus/infoText14.xml\" xAlign=\"center\" yAlign=\"top\" x=\"{x}\" y=\"{y}\" />\n"
    )
}

fn label(right: i32, y: i32, text: &str) -> String {
    format!(
        "\t\t<text string=\"{text}\" font=\"resources/menus/infoText14.xml\" xAlign=\"right\" yAlign=\"top\" x=\"{right}\" y=\"{y}\" />\n"
    )
}

fn screen(name: &str, title: &str, body: &str) -> String {
    format!(
        "<screen name=\"{name}\">\n\t<group name=\"popUp\" x=\"92\" y=\"50\">\n\
         \t\t<image name=\"background\" file=\"resources\\menus\\popupBG.jpg\" />\n\
         \t\t<text string=\"{title}\" font=\"resources/menus/menuFont.xml\" xAlign=\"center\" yAlign=\"top\" x=\"228\" y=\"3\" />\n\
         {body}\t</group>\n</screen>\n"
    )
}

/// Edit, in the room: change your name, colour and species without leaving it.
fn edit() -> String {
    small(214, 332, "Edit", "onlineEdit")
}

fn back(action: &str) -> String {
    small(319, 332, "Back", action)
}

/// Every online pop-up: (archive path, XML).
pub fn screens() -> Vec<(&'static str, String)> {
    let rows: String = (0..ROWS)
        .map(|i| {
            format!(
                "\t\t<imageButton upImg=\"{}\" overImg=\"{}\" x=\"{ROW_X}\" y=\"{}\" action=\"onlineRoom{i}\" \
                 overSound=\"resources/sounds/mouseOver.wav\" activeSound=\"resources/sounds/mouseDown.wav\" />\n",
                ROW_NORMAL.replace('/', "\\"),
                ROW_HIGH.replace('/', "\\"),
                ROW_Y + i * ROW_STEP
            )
        })
        .collect();
    let swatches: String = (0..COLORS.len() as i32)
        .map(|i| button(&format!("onlineColor{i}"), SWATCH_X + i * SWATCH_STEP, SWATCH_Y, &format!("onlineColor{i}")))
        .collect();
    vec![
        // Create a room or look for one; your name and fish colour.
        (
            ONLINE_SCREEN,
            screen(
                "OnlineScreen",
                "Play Online",
                &(info(228, 44, "Race up to 4 friends on your network, or over a VPN.")
                    + &big(62, "Create", "onlineHost")
                    + &big(132, "Connect", "onlineJoin")
                    + &label(NAME_X - 12, NAME_Y + 9, "Name")
                    + &button("onlineName", NAME_X, NAME_Y, "onlineName")
                    + &swatches
                    + &button("onlineSpeciesPrev", ARROW_PREV_X, ARROW_Y, "onlineSpeciesPrev")
                    + &button("onlineSpeciesNext", ARROW_NEXT_X, ARROW_Y, "onlineSpeciesNext")
                    + &back("onlineBack")),
            ),
        ),
        // The rooms that answered: one row each (drawn by the DLL), click one to join it.
        (
            "config/onlinerooms.xml",
            screen(
                "OnlineRooms",
                "Find a Room",
                &(info(228, 44, "Click a room to join it.") + &rows + &back("onlineLeave")),
            ),
        ),
        // The host's room: who is in it, and the two races to start.
        (
            "config/onlinelobbyhost.xml",
            screen(
                "OnlineLobbyHost",
                "Room",
                &(info(124, 238, "New Game")
                    + &info(332, 238, "Time Attack")
                    + &small(124, 258, "Go", "onlineGoNew")
                    + &small(332, 258, "Go", "onlineGoTime")
                    + &edit()
                    + &back("onlineLeave")),
            ),
        ),
        // The same, when the host has a saved race: it can carry on from it.
        (
            "config/onlinelobbyhostsaved.xml",
            screen(
                "OnlineLobbyHostSaved",
                "Room",
                &(info(84, 238, "New Game")
                    + &info(228, 238, "Saved Race")
                    + &info(372, 238, "Time Attack")
                    + &small(84, 258, "Go", "onlineGoNew")
                    + &small(228, 258, "Go", "onlineGoSaved")
                    + &small(372, 258, "Go", "onlineGoTime")
                    + &edit()
                    + &back("onlineLeave")),
            ),
        ),
        // A player's view of the room before they are ready, and after.
        (
            "config/onlinelobbyguest.xml",
            // Ready and Cancel use the l and y added to the button font (button_font.rs).
            screen(
                "OnlineLobbyGuest",
                "Room",
                &(small(110, 332, "Ready", "onlineReady") + &edit() + &back("onlineLeave")),
            ),
        ),
        (
            "config/onlinelobbyready.xml",
            screen(
                "OnlineLobbyReady",
                "Room",
                &(small(110, 332, "Cancel", "onlineUnready") + &edit() + &back("onlineLeave")),
            ),
        ),
        // Edit, from inside a room: your name, fish colour and species, as on the Online
        // screen; the others see the change at once. Back returns to the room.
        (
            "config/onlineprofile.xml",
            screen(
                "OnlineProfile",
                "Your Fish",
                &(info(228, 44, "The others in the room see your changes at once.")
                    + &label(NAME_X - 12, NAME_Y + 9, "Name")
                    + &button("onlineName", NAME_X, NAME_Y, "onlineName")
                    + &swatches
                    + &button("onlineSpeciesPrev", ARROW_PREV_X, ARROW_Y, "onlineSpeciesPrev")
                    + &button("onlineSpeciesNext", ARROW_NEXT_X, ARROW_Y, "onlineSpeciesNext")
                    + &back("onlineEditDone")),
            ),
        ),
    ]
}

/// A round, lit bead per colour; colour 0 (the fish as drawn) is split gold and orange.
fn swatch(color: Option<[u8; 3]>, lit: bool) -> RgbaImage {
    let big = SWATCH * 4; // drawn large, then scaled down for smooth edges
    let pad = 10.0;
    let bx = [pad, pad, big as f32 - pad, big as f32 - pad];
    let mut im = RgbaImage::new(big, big);
    for y in 0..big {
        for x in 0..big {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if !in_ellipse(px, py, bx) {
                continue;
            }
            let c = match color {
                Some(c) => c,
                None => {
                    let a = angle_in(px, py, bx);
                    if (135.0..315.0).contains(&a) { [255, 200, 60] } else { [240, 110, 40] }
                }
            };
            im.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
        }
    }
    // A soft highlight at the top left, as on the game's bubbles.
    let b = big as f32;
    let shine_box = [b * 0.22, b * 0.16, b * 0.55, b * 0.42];
    let mut shine = Gray::new(big, big);
    for y in 0..big {
        for x in 0..big {
            if in_ellipse(x as f32 + 0.5, y as f32 + 0.5, shine_box) {
                shine.put_pixel(x, y, Luma([if lit { 150 } else { 110 }]));
            }
        }
    }
    let shine = imageops::blur(&shine, b * 0.05);
    for (x, y, p) in im.enumerate_pixels_mut() {
        let s = shine.get_pixel(x, y)[0] as f32 * p[3] as f32 / 255.0 / 255.0;
        for c in 0..3 {
            p[c] = (p[c] as f32 * (1.0 - s) + 255.0 * s).round() as u8;
        }
    }
    // The rim: see-through white (it replaces the bead's pixels, as PIL's outline does).
    let width = if lit { 8.0 } else { 6.0 };
    let inner = [bx[0] + width, bx[1] + width, bx[2] - width, bx[3] - width];
    let rim = if lit { 235 } else { 150 };
    for (x, y, p) in im.enumerate_pixels_mut() {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        if in_ellipse(px, py, bx) && !in_ellipse(px, py, inner) {
            *p = Rgba([255, 255, 255, rim]);
        }
    }
    imageops::resize(&im, SWATCH, SWATCH, imageops::FilterType::Lanczos3)
}

/// A round see-through button with an arrow on it, pointing left or right.
fn arrow(right: bool, lit: bool) -> RgbaImage {
    let big = ARROW * 4;
    let b = big as f32;
    let pad = 6.0;
    let bx = [pad, pad, b - pad, b - pad];
    let width = if lit { 8.0 } else { 6.0 };
    let inner = [bx[0] + width, bx[1] + width, bx[2] - width, bx[3] - width];
    let mut im = RgbaImage::new(big, big);
    for y in 0..big {
        for x in 0..big {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if !in_ellipse(px, py, bx) {
                continue;
            }
            // The arrow: a triangle pointing out of the middle.
            let (u, v) = ((px - b / 2.0) / (b / 2.0), (py - b / 2.0) / (b / 2.0));
            let u = if right { u } else { -u };
            let in_arrow = (-0.25..0.4).contains(&u) && v.abs() < (0.4 - u) * 0.85;
            let p = if in_arrow {
                [255, 255, 255, 255]
            } else if !in_ellipse(px, py, inner) {
                [255, 255, 255, if lit { 235 } else { 150 }]
            } else {
                [20, 60, 140, if lit { 150 } else { 100 }]
            };
            im.put_pixel(x, y, Rgba(p));
        }
    }
    imageops::resize(&im, ARROW, ARROW, imageops::FilterType::Lanczos3)
}

pub fn add_screen(archive: &mut Archive) {
    for (name, xml) in screens() {
        archive.put_text(name, &xml.replace('\n', "\r\n"));
    }
    // The room rows: almost invisible, and a soft light bar under the mouse.
    archive.put(
        &ROW_NORMAL.to_lowercase(),
        png_rgba(&rounded_box(ROW_W, ROW_H, 12.0, [255, 255, 255, 10], [255, 255, 255, 40], 2.0)),
    );
    archive.put(
        &ROW_HIGH.to_lowercase(),
        png_rgba(&rounded_box(ROW_W, ROW_H, 12.0, [255, 255, 255, 60], [255, 255, 255, 150], 2.0)),
    );
    // The name box: a dark rounded field, lit under the mouse.
    archive.put(
        &NAME_NORMAL.to_lowercase(),
        png_rgba(&rounded_box(NAME_W, NAME_H, 10.0, [0, 20, 60, 110], [255, 255, 255, 110], 2.0)),
    );
    archive.put(
        &NAME_HIGH.to_lowercase(),
        png_rgba(&rounded_box(NAME_W, NAME_H, 10.0, [0, 20, 60, 110], [255, 255, 255, 220], 2.0)),
    );
    for (name, right) in [("prev", false), ("next", true)] {
        archive.put(&format!("resources/menus/onlinespecies{name}normal.png"), png_rgba(&arrow(right, false)));
        archive.put(&format!("resources/menus/onlinespecies{name}high.png"), png_rgba(&arrow(right, true)));
    }
    for (i, c) in COLORS.iter().enumerate() {
        archive.put(&format!("resources/menus/onlinecolor{i}normal.png"), png_rgba(&swatch(*c, false)));
        archive.put(&format!("resources/menus/onlinecolor{i}high.png"), png_rgba(&swatch(*c, true)));
    }
}

fn u32_at(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]])
}

/// Make the exe load ffmod.dll before it starts.
pub fn add_loader(mut out: Vec<u8>) -> Result<Vec<u8>, String> {
    let pe = u32_at(&out, 0x3C) as usize;
    let opt = pe + 24;
    if u32_at(&out, opt + 16) != OLD_ENTRY_RVA {
        return Err("FeedingFrenzy.exe is not the version this patch expects (entry point)".into());
    }
    if out[STUB_FILE..STUB_FILE + 32].iter().any(|&b| b != 0) {
        return Err("FeedingFrenzy.exe is not the version this patch expects (no room for the loader)".into());
    }
    let stub_va = IMAGE_BASE + STUB_RVA;
    let code_len = 5 + 6 + 5;
    let name_va = stub_va + code_len;
    let jmp_from = stub_va + code_len;
    let mut blob = vec![0x68];
    blob.extend_from_slice(&name_va.to_le_bytes()); // push "ffmod.dll"
    blob.extend_from_slice(&[0xFF, 0x15]);
    blob.extend_from_slice(&LOADLIBRARYA_IAT.to_le_bytes()); // call [LoadLibraryA]
    blob.push(0xE9);
    blob.extend_from_slice(&((IMAGE_BASE + OLD_ENTRY_RVA) as i64 - jmp_from as i64).to_le_bytes()[..4]); // jmp game entry
    blob.extend_from_slice(DLL_NAME);
    out[STUB_FILE..STUB_FILE + blob.len()].copy_from_slice(&blob);
    out[opt + 16..opt + 20].copy_from_slice(&STUB_RVA.to_le_bytes());

    // Let the loader map the bytes past the old end of the code.
    let sections = opt + u16::from_le_bytes([out[pe + 20], out[pe + 21]]) as usize;
    let vsize_off = sections + 8; // .text is the first section
    let need = STUB_RVA - 0x1000 + blob.len() as u32;
    if u32_at(&out, vsize_off) < need {
        out[vsize_off..vsize_off + 4].copy_from_slice(&need.to_le_bytes());
    }
    Ok(out)
}

/// ffmod.dll carried inside a release build (see build.rs).
#[cfg(embed_ffmod)]
const EMBEDDED_DLL: Option<&[u8]> = Some(include_bytes!(env!("FFMOD_DLL")));
#[cfg(not(embed_ffmod))]
const EMBEDDED_DLL: Option<&[u8]> = None;

/// The ffmod.dll to install: the one inside a release build, else the one next to this
/// program (a development build). In a release the copy next to the program may be the
/// game's old one, so the one inside wins.
pub fn dll_bytes() -> Option<Vec<u8>> {
    if let Some(b) = EMBEDDED_DLL {
        return Some(b.to_vec());
    }
    let here = std::env::current_exe().ok()?.with_file_name("ffmod.dll");
    std::fs::read(here).ok()
}

/// Write ffmod.dll next to the game.
pub fn install_dll(folder: &Path) -> Result<bool, String> {
    let Some(bytes) = dll_bytes() else { return Ok(false) };
    std::fs::write(folder.join("ffmod.dll"), bytes).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) {
            "ffmod.dll is in use: close Feeding Frenzy and run this again".to_string()
        } else {
            e.to_string()
        }
    })?;
    Ok(true)
}
