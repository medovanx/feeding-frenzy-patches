//! Play the patched game on this PC and check it works.
//!
//! Usage: fftest <test> [game folder]      (run ffpatch first)
//!
//! Tests:
//!   online   a full room: six windowed copies, one creating a room, four joining it from
//!            the rooms list and a sixth told it is full; the race and the stage start
//!            together, every game draws the others' fish in their colours, everyone sees
//!            players leave, and when the host goes the first to have joined takes over
//!   resume   two copies with saved races carry on from the host's saved stage, each with
//!            their own score and lives
//!   name     typing a name and picking a fish colour on the Online screen is kept
//!   screens  one stage of every backdrop (and Time Attack) fills the wide screen
//!   bubble   the Game Options bubble, taken apart and rebuilt the way the Online bubble
//!            is made, matches the game's file
//!   install  the patcher patches and restores a scratch game folder, adding cnc-ddraw
//!            when the game has none and keeping a player's own
//!   species  a stage plays with each of the seven player species as your fish
//!   sea      the shared sea: a player's sea shows the host's fish, and eaten fish go
//!   bite     players eat each other: a bigger fish eats another player, who dies in its game
//!   chase    the host's fish react to another player (its shrimp flee a still player)
//!   chat     a message typed in a race shows in the other player's game
//!   pause    the host's pause pauses the other player, and the host's resume resumes them
//!   latejoin a player joining a room mid-race is sent to the host's stage and plays it
//!   blip     a player's connection drops mid-race and they join the same room again
//!   version  a room of another version shows as "other version" and is not joined
//!   edit     a player in a room changes their name, colour and species, and the host gets them
//!   all      every test above
//!
//! Screenshots are saved next to the copies (in %TEMP%). Exit code 0 when every check passes.

mod harness;
mod tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(which) = args.first().cloned() else {
        eprintln!(
            "usage: fftest online|resume|name|screens|bubble|install|species|sea|bite|chase|chat|pause|latejoin|blip|version|edit|all [game folder]"
        );
        std::process::exit(2);
    };
    let folder = match ffpatch::game_dir(args.get(1).map(String::as_str)) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // The tests play the ffmod.dll in the game folder: say so when it is not the one built
    // next to fftest (run ffpatch from there first).
    let built = std::env::current_exe().ok().and_then(|e| std::fs::read(e.with_file_name("ffmod.dll")).ok());
    if let Some(built) = built
        && std::fs::read(folder.join("ffmod.dll")).ok().as_ref() != Some(&built)
    {
        println!("(the game folder's ffmod.dll is not the one built next to fftest: run that ffpatch first)");
    }
    let run = |name: &str| -> bool {
        println!("== {name}");
        match name {
            "online" => tests::online(&folder),
            "resume" => tests::resume(&folder),
            "name" => tests::name(&folder),
            "screens" => tests::screens(&folder),
            "bubble" => tests::bubble(&folder),
            "install" => tests::install(&folder),
            "species" => tests::species(&folder),
            "sea" => tests::sea(&folder),
            "bite" => tests::bite(&folder),
            "chase" => tests::chase(&folder),
            "chat" => tests::chat(&folder),
            "pause" => tests::pause(&folder),
            "latejoin" => tests::latejoin(&folder),
            "blip" => tests::blip(&folder),
            "version" => tests::version(&folder),
            "edit" => tests::edit(&folder),
            _ => {
                eprintln!("no test called {name}");
                false
            }
        }
    };
    let ok = if which == "all" {
        // Every test runs, even after one fails.
        let results: Vec<bool> = [
            "bubble", "install", "name", "resume", "screens", "species", "sea", "bite", "chase", "chat", "pause",
            "latejoin", "blip", "version", "edit", "online",
        ]
        .iter()
        .map(|t| run(t))
        .collect();
        results.iter().all(|&ok| ok)
    } else {
        run(&which)
    };
    std::process::exit(if ok { 0 } else { 1 });
}
