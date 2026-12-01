//! cnc-ddraw (github.com/FunkyFr3sh/cnc-ddraw, MIT): a DirectDraw replacement that gives
//! the game a sharp, borderless fullscreen picture on modern Windows. The copy in
//! bin/cnc-ddraw is built into the patcher, which puts it next to the game when the game
//! has none yet, with settings of our own and its license, and takes it away again on
//! --restore.

use std::path::Path;

const DLL: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bin/cnc-ddraw/ddraw.dll"));
const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bin/cnc-ddraw/LICENSE"));
const LICENSE_FILE: &str = "ddraw-LICENSE.txt";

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

/// What install did, for the patcher to say.
#[derive(Debug, PartialEq, Eq)]
pub enum Installed {
    Added,
    Kept,
}

/// Put cnc-ddraw next to the game, unless it has a ddraw.dll already (then the player's
/// own copy and settings are left alone).
pub fn install(folder: &Path) -> Result<Installed, String> {
    let dll = folder.join("ddraw.dll");
    if dll.exists() {
        return Ok(Installed::Kept);
    }
    std::fs::write(&dll, DLL).map_err(|e| format!("{}: {e}", dll.display()))?;
    let notice = format!("ddraw.dll is cnc-ddraw (https://github.com/FunkyFr3sh/cnc-ddraw), unchanged.\n\n{LICENSE}");
    std::fs::write(folder.join(LICENSE_FILE), notice.replace('\n', "\r\n")).map_err(|e| e.to_string())?;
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
    let same_dll = std::fs::read(&dll).is_ok_and(|have| have == DLL);
    let our_ini = std::fs::read_to_string(&ini).is_ok_and(|t| t.starts_with(MARK));
    if !(same_dll && our_ini) {
        return Ok(false);
    }
    std::fs::remove_file(&dll).map_err(|e| format!("{}: {e} (close Feeding Frenzy first)", dll.display()))?;
    std::fs::remove_file(&ini).map_err(|e| format!("{}: {e}", ini.display()))?;
    let _ = std::fs::remove_file(folder.join(LICENSE_FILE));
    Ok(true)
}
