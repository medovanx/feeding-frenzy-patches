//! Patch Feeding Frenzy: widescreen, and online play.
//!
//! Put this program in the game folder (next to FeedingFrenzy.exe) and run it.
//!
//! Usage: ffpatch [game folder]             (default: the folder holding FeedingFrenzy.exe
//!                                           where this program is, or above it)
//!        ffpatch --restore [game folder]
//!
//! The first run copies FFArchive.saf and FeedingFrenzy.exe to .orig backups. Every run
//! builds the patched files from those untouched copies, so running it again is safe.

use windows_sys::Win32::System::Console::GetConsoleProcessList;

/// Started with a double-click: the console window is this program's alone, and closes
/// when it ends, so wait for a key first to let the player read what happened.
fn own_console() -> bool {
    let mut ids = [0u32; 4];
    // SAFETY: plain Win32 call with our buffer.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
}

fn main() {
    println!("Feeding Frenzy patches {} (widescreen and online play)", env!("CARGO_PKG_VERSION"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let restore = args.first().is_some_and(|a| a == "--restore");
    let rest: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--restore").collect();
    let result = ffpatch::game_dir(rest.first().copied())
        .and_then(|dir| if restore { ffpatch::restore(&dir) } else { ffpatch::patch(&dir) });
    let failed = result.is_err();
    match result {
        Ok(()) if !restore => println!("Done. Start Feeding Frenzy and click the Online bubble to race your friends."),
        Ok(()) => println!("Done. The game is back as it was."),
        Err(e) => eprintln!("{e}"),
    }
    if own_console() {
        println!("\nPress Enter to close this window.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    std::process::exit(if failed { 1 } else { 0 });
}
