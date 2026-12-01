//! cnc-ddraw (github.com/FunkyFr3sh/cnc-ddraw, MIT): a DirectDraw replacement that gives
//! the game a sharp, borderless fullscreen picture on modern Windows. A copy ships in
//! bin/cnc-ddraw; the patcher puts it next to the game when the game has none yet, with
//! settings of our own, and takes it away again on --restore.

use std::path::{Path, PathBuf};

const MARK: &str = "; Written by ffpatch";

const INI: &str = "; Written by ffpatch (Feeding Frenzy patches): cnc-ddraw settings for the game.
; Every setting is explained at https://github.com/FunkyFr3sh/cnc-ddraw
[ddraw]
; Borderless fullscreen at the monitor's own resolution, the picture scaled up and kept 16:9.
fullscreen=true
windowed=true
maintas=true
boxing=false
width=0
height=0
; Smooth scaling (no shader files are shipped).
renderer=auto
d3d9_filter=2
vsync=true
maxfps=-1
adjmouse=true
nonexclusive=true
singlecpu=true
hook=4
savesettings=0
";

/// The bundled ddraw.dll: in cnc-ddraw next to this program (bin/), or in bin/cnc-ddraw
/// of a folder above it (a build in target/).
pub fn bundled() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let mut dir = me.parent();
    while let Some(d) = dir {
        for p in [d.join("cnc-ddraw").join("ddraw.dll"), d.join("bin").join("cnc-ddraw").join("ddraw.dll")] {
            if p.exists() {
                return Some(p);
            }
        }
        dir = d.parent();
    }
    None
}

/// What install did, for the patcher to say.
#[derive(Debug, PartialEq, Eq)]
pub enum Installed {
    Added,
    Kept,
    NotBundled,
}

/// Put cnc-ddraw next to the game, unless it has a ddraw.dll already (then the player's
/// own copy and settings are left alone).
pub fn install(folder: &Path) -> Result<Installed, String> {
    let dll = folder.join("ddraw.dll");
    if dll.exists() {
        return Ok(Installed::Kept);
    }
    let Some(src) = bundled() else { return Ok(Installed::NotBundled) };
    std::fs::copy(&src, &dll).map_err(|e| format!("{}: {e}", dll.display()))?;
    // Our settings go with our copy; a ddraw.ini left from another copy is kept as .bak.
    let ini = folder.join("ddraw.ini");
    if ini.exists() && !std::fs::read_to_string(&ini).is_ok_and(|t| t.starts_with(MARK)) {
        let _ = std::fs::rename(&ini, folder.join("ddraw.ini.bak"));
    }
    std::fs::write(&ini, INI.replace('\n', "\r\n")).map_err(|e| format!("{}: {e}", ini.display()))?;
    Ok(Installed::Added)
}

/// Take away what install added: only when the dll is the bundled one and the ini is
/// ours, so a player's own cnc-ddraw (even the same version) stays.
pub fn remove(folder: &Path) -> Result<bool, String> {
    let (dll, ini) = (folder.join("ddraw.dll"), folder.join("ddraw.ini"));
    let same_dll = match (bundled(), std::fs::read(&dll)) {
        (Some(src), Ok(have)) => std::fs::read(src).is_ok_and(|b| b == have),
        _ => false,
    };
    let our_ini = std::fs::read_to_string(&ini).is_ok_and(|t| t.starts_with(MARK));
    if !(same_dll && our_ini) {
        return Ok(false);
    }
    std::fs::remove_file(&dll).map_err(|e| format!("{}: {e} (close Feeding Frenzy first)", dll.display()))?;
    std::fs::remove_file(&ini).map_err(|e| format!("{}: {e}", ini.display()))?;
    Ok(true)
}
