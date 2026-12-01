//! The patch for Feeding Frenzy: widescreen, the Online bubble and pop-ups, and the few
//! bytes that make the game load ffmod.dll. Everything is built from the player's own copy
//! of the game; nothing from the game is stored in this repo.

pub mod bubble;
pub mod ddraw;
pub mod img;
pub mod online;
pub mod widescreen;

use saf::Archive;
use std::path::{Path, PathBuf};

const ACTION: &str = "online";
/// Menu coordinates are the game's 640 x 480 screen; the bubble's centre goes here.
const POSITION: (i32, i32) = (125, 268);
const NORMAL_PNG: &str = "resources/menus/mainOnlineNormal.png";
const HIGH_PNG: &str = "resources/menus/mainOnlineHigh.png";
const MAIN_MENU: &str = "config/mainmenu.xml";
pub const FILES: [&str; 2] = ["FFArchive.saf", "FeedingFrenzy.exe"];

fn add_online_bubble(archive: &mut Archive) -> Result<(), String> {
    let (normal, high) = bubble::make(archive)?;
    archive.put(NORMAL_PNG, normal);
    archive.put(HIGH_PNG, high);
    let menu = archive.text(MAIN_MENU)?;
    let crlf = menu.contains("\r\n");
    let fix = |s: &str| if crlf { s.replace('\n', "\r\n") } else { s.to_string() };
    let anchor = fix("\t</group>\n\t\n\t<group name=\"newGameHelper\">");
    if !menu.contains(&anchor) {
        return Err("mainmenu.xml is not the version this patch expects".into());
    }
    let button = fix(&format!(
        "\n\t\t<imageButton name=\"onlineBtnImg\"\n\t\t\t\t\tupImg=\"{}\"\n\t\t\t\t\toverImg=\"{}\"\n\t\t\t\t\tpivot=\"center\"\n\
         \t\t\t\t\tx=\"{}\" y=\"{}\" action=\"{ACTION}\"\n\t\t\t\t\toverSound=\"resources/sounds/mouseOver.wav\"\n\
         \t\t\t\t\tactiveSound=\"resources/sounds/mouseDown.wav\"\n\t\t/>\n",
        NORMAL_PNG.replace('/', "\\"),
        HIGH_PNG.replace('/', "\\"),
        POSITION.0,
        POSITION.1
    ));
    let menu = menu.replacen(&anchor, &(button + &anchor), 1);
    archive.put_text(MAIN_MENU, &menu);
    Ok(())
}

/// The patched archive, built from the untouched one.
pub fn build_archive(orig: &Path) -> Result<Archive, String> {
    let mut archive = Archive::load(orig)?;
    add_online_bubble(&mut archive)?;
    online::add_screen(&mut archive);
    widescreen::patch_archive(&mut archive)?;
    Ok(archive)
}

/// The patched exe, built from the untouched one.
pub fn build_exe(orig: &[u8]) -> Result<Vec<u8>, String> {
    online::add_loader(widescreen::patch_exe(orig.to_vec())?)
}

/// Write a file through a temporary one, so a half-written file is never left behind.
pub fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} is in use: close Feeding Frenzy and run this again", path.file_name().unwrap().to_string_lossy())
    })
}

/// The game folder: the one given, else the first folder holding FeedingFrenzy.exe from
/// this program's folder upwards, else from the current folder upwards.
pub fn game_dir(arg: Option<&str>) -> Result<PathBuf, String> {
    if let Some(a) = arg {
        return Ok(PathBuf::from(a));
    }
    let mut starts = Vec::new();
    if let Ok(me) = std::env::current_exe() {
        starts.push(me);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd.join("x"));
    }
    for start in starts {
        let mut dir = start.parent();
        while let Some(d) = dir {
            if d.join("FeedingFrenzy.exe").exists() {
                return Ok(d.to_path_buf());
            }
            dir = d.parent();
        }
    }
    Err("Could not find FeedingFrenzy.exe: put Patches in the game folder, or give the game folder".into())
}

pub fn patch(folder: &Path) -> Result<(), String> {
    for name in FILES {
        let live = folder.join(name);
        let orig = folder.join(format!("{name}.orig"));
        if !orig.exists() {
            std::fs::copy(&live, &orig).map_err(|e| format!("{}: {e}", live.display()))?;
            println!("Backed up {name} to {name}.orig");
        }
    }
    let archive = build_archive(&folder.join("FFArchive.saf.orig"))?;
    write(&folder.join("FFArchive.saf"), &archive.to_bytes())?;
    let exe = std::fs::read(folder.join("FeedingFrenzy.exe.orig")).map_err(|e| e.to_string())?;
    write(&folder.join("FeedingFrenzy.exe"), &build_exe(&exe)?)?;
    if !online::install_dll(folder)? {
        println!("Warning: ffmod.dll was not found next to ffpatch.exe; online play will not work");
    }
    match ddraw::install(folder)? {
        ddraw::Installed::Added => println!("Added cnc-ddraw (ddraw.dll and ddraw.ini) for a sharp fullscreen picture"),
        ddraw::Installed::Kept => println!("Kept the ddraw.dll already in the game folder"),
        ddraw::Installed::NotBundled => println!("Warning: cnc-ddraw was not found next to ffpatch.exe"),
    }
    println!("Patched: widescreen 854 x 480, online play");
    Ok(())
}

pub fn restore(folder: &Path) -> Result<(), String> {
    for name in FILES {
        let orig = folder.join(format!("{name}.orig"));
        if orig.exists() {
            let data = std::fs::read(&orig).map_err(|e| e.to_string())?;
            write(&folder.join(name), &data)?;
            println!("{name} restored");
        }
    }
    if ddraw::remove(folder)? {
        println!("cnc-ddraw removed");
    }
    Ok(())
}
