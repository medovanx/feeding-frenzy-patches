//! Patch Feeding Frenzy: widescreen, and online play.
//!
//! Usage: ffpatch [game folder]             (default: the folder holding FeedingFrenzy.exe
//!                                           above this program)
//!        ffpatch --restore [game folder]
//!
//! The first run copies FFArchive.saf and FeedingFrenzy.exe to .orig backups. Every run
//! builds the patched files from those untouched copies, so running it again is safe.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let restore = args.first().is_some_and(|a| a == "--restore");
    let rest: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--restore").collect();
    let result = ffpatch::game_dir(rest.first().copied())
        .and_then(|dir| if restore { ffpatch::restore(&dir) } else { ffpatch::patch(&dir) });
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
