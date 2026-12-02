//! The tests. Each returns true when every check passed.

use crate::harness::*;
use regex::Regex;
use saf::Archive;
use std::collections::BTreeMap;
use std::path::Path;

const PLAYERS: [&str; 5] = ["Host", "Ann", "Ben", "Cat", "Dan"]; // a full room; "Eve" then finds it full
const COLOR_NAMES: [&str; 9] = ["As drawn", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"];

const SPECIES_NAMES: [&str; 8] = ["The stage's fish", "Angel", "Eddie", "J.D.", "Leon", "Orca", "Spike", "Max"];

fn species_of(name: &str) -> i32 {
    match name {
        "Host" => 3, // J.D.
        "Ann" => 0,  // the stage's own fish
        "Ben" => 7,  // Max
        "Cat" => 4,  // Leon
        "Dan" => 2,  // Eddie
        _ => 0,
    }
}

fn colour_of(name: &str) -> i32 {
    match name {
        "Host" => 6,
        "Ann" => 1,
        "Ben" => 0, // keeps the fish as drawn
        "Cat" => 4,
        "Dan" => 8,
        _ => 0,
    }
}

fn dump_logs(dirs: &BTreeMap<&str, std::path::PathBuf>) {
    for (n, d) in dirs {
        let l = read_log(d);
        println!("\n{n} log:\n{}", &l[l.len().saturating_sub(2500)..]);
    }
}

/// A full online room on this PC.
pub fn online(folder: &Path) -> bool {
    let base = temp("ffmod-test");
    close_leftovers(&base);
    let names: Vec<&str> = PLAYERS.iter().copied().chain(["Eve"]).collect();
    let dirs: BTreeMap<&str, _> = names.iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    for (i, n) in names.iter().enumerate() {
        let i = i as i32;
        make_copy(folder, &dirs[n], if i == 0 { 0 } else { 700 + 60 * i }, 40 + 50 * i);
    }
    let log = |n: &str| read_log(&dirs[n]);
    let every =
        |cond: &dyn Fn(&str) -> bool, who: &[&str], secs: f64| wait_for(|| who.iter().all(|n| cond(&log(n))), secs);
    let guests = &PLAYERS[1..];
    let mut procs = BTreeMap::new();
    procs.insert(
        "Host",
        start(
            &dirs["Host"],
            Start {
                players: PLAYERS.len(),
                color: Some(colour_of("Host")),
                env: vec![("FFMOD_SPECIES", species_of("Host").to_string())],
                ..Start::new("host", "Host")
            },
        ),
    );
    sleep(3.0);
    for n in guests {
        let env = vec![("FFMOD_SPECIES", species_of(n).to_string())];
        procs.insert(*n, start(&dirs[n], Start { color: Some(colour_of(n)), env, ..Start::new("join", n) }));
        sleep(1.0);
    }
    let shot = |procs: &BTreeMap<&str, std::process::Child>, n: &str, file: &str| {
        screenshot(procs[n].id(), &base.join(file));
    };
    let mut c = Checks::default();
    c.check(
        "all five games load ffmod.dll and hook the game",
        every(&|l| l.contains("hooks in place"), &PLAYERS, 40.0),
    );
    // Rarely (once in a few hundred starts) a game stays on a black screen as it starts up:
    // name it, rather than leave it to fail everything after.
    if !every(&|l| l.contains("-> 1"), &PLAYERS, 40.0) {
        let stuck: Vec<&str> = PLAYERS.iter().copied().filter(|n| !log(n).contains("-> 1")).collect();
        c.check(&format!("every game gets to its menus (stuck starting up: {})", stuck.join(", ")), false);
    }
    c.check(
        "every player finds the host's room in the rooms list",
        every(&|l| l.contains("rooms listed: 1"), guests, 40.0),
    );
    c.check(
        "all four players join the room",
        every(&|l| l.contains("net: In Host's room"), guests, 30.0)
            && wait_for(|| guests.iter().all(|n| log("Host").contains(&format!("{n} joined the room"))), 10.0),
    );
    c.check(
        "everyone clicks Ready and the host sees them all ready",
        wait_for(|| log("Host").contains("auto: everyone is ready (5 players)"), 30.0),
    );
    shot(&procs, "Host", "lobby-host.png");
    shot(&procs, "Ann", "lobby-guest.png");

    procs.insert("Eve", start(&dirs["Eve"], Start::new("join", "Eve")));
    if wait_for(|| log("Eve").contains("rooms listed: 1"), 40.0) {
        sleep(0.7);
        shot(&procs, "Eve", "rooms.png");
    }
    c.check(
        "a sixth player is turned away: the room is full",
        wait_for(|| log("Eve").contains("The room is full"), 30.0),
    );
    kill(procs.get_mut("Eve").unwrap());

    c.check(
        "the host starts the race and every game follows",
        every(&|l| l.contains("race begins: mode 0 (from another player)"), guests, 30.0),
    );
    c.check(
        "the host continues into the stage and every game follows",
        every(&|l| l.contains("stage action: stageStart (from another player)"), guests, 45.0),
    );
    c.check("all five stages are running", every(&|l| l.contains("playing: "), &PLAYERS, 30.0));
    c.check(
        "every player's game saves the race as the stage begins",
        every(&|l| l.contains("saved race: mode 0, stage 0"), &PLAYERS, 15.0),
    );
    c.check(
        "each game shows all five players' scores",
        every(&|l| l.contains("scores: mine") && l.contains("(5 players)"), &PLAYERS, 30.0),
    );
    c.check(
        "each game draws the other four players' fish",
        every(&|l| l.lines().filter(|x| x.contains("drawing ") && x.contains("'s fish")).count() >= 4, &PLAYERS, 30.0),
    );
    // "drawing Ann's fish (Stage 1: ... at 427,-91, colour 1, species 0)"
    let drawn = Regex::new(r"drawing (\w+)'s fish \(.*, colour (\d+), species (\d+)\)").unwrap();
    let drawn_as = |l: &str, other: &str| -> Option<(i32, i32)> {
        drawn.captures_iter(l).find(|c| &c[1] == other).map(|c| (c[2].parse().unwrap(), c[3].parse().unwrap()))
    };
    let own = |n: &str| {
        format!("your fish: {} {}", COLOR_NAMES[colour_of(n) as usize], SPECIES_NAMES[species_of(n) as usize])
    };
    c.check(
        "every game draws each fish in its player's colour and species, and its own too",
        PLAYERS.iter().all(|n| {
            let l = log(n);
            PLAYERS.iter().filter(|o| *o != n).all(|o| drawn_as(&l, o) == Some((colour_of(o), species_of(o))))
                && l.contains(&own(n)) == (colour_of(n) > 0 || species_of(n) > 0)
        }),
    );
    c.check(
        "a player with another species gets its body (mouth, hit box and eating) too",
        PLAYERS.iter().all(|n| log(n).contains("your fish's body:") == (species_of(n) > 0)),
    );

    // Swim the host's fish around with the mouse; the others must see it move.
    let host_at = |l: &str| {
        l.lines()
            .filter(|x| x.contains("fish of Host at"))
            .map(|x| x.split(" at ").nth(1).unwrap_or("").to_string())
            .collect::<Vec<_>>()
    };
    let before: BTreeMap<&str, usize> = guests.iter().map(|n| (*n, host_at(&log(n)).len())).collect();
    swim_mouse(procs["Host"].id(), 8.0);
    let moved = guests.iter().all(|n| {
        let mut seen = host_at(&log(n)).split_off(before[n]);
        seen.sort();
        seen.dedup();
        seen.len() >= 2
    });
    c.check("every player sees the host's fish swim around", moved);
    sleep(1.0);
    for n in ["Host", "Ann"] {
        shot(&procs, n, &format!("race-{}.png", n.to_lowercase()));
    }

    kill(procs.get_mut("Dan").unwrap());
    c.check(
        "the host and the others notice when a player leaves",
        wait_for(|| log("Host").contains("Dan left the room") && log("Ann").contains("Dan left the room"), 15.0),
    );
    // The players join at the same moment, so who got in first (and takes over) is in the
    // host's log: the first of those still there.
    let host_log = log("Host");
    let mut order: Vec<&str> = ["Ann", "Ben", "Cat"]
        .into_iter()
        .filter_map(|n| host_log.find(&format!("{n} joined the room")).map(|at| (at, n)))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .collect();
    if order.len() < 3 {
        order = vec!["Ann", "Ben", "Cat"];
    }
    let (next, others) = (order[0], [order[1], order[2]]);
    close_window(procs["Host"].id());
    let code = wait_exit(procs.get_mut("Host").unwrap(), 15.0);
    c.check("the host's game closes cleanly", code == Some(0));
    c.check(
        &format!("the players still there see the host leave, and the first to have joined ({next}) takes over"),
        every(&|l| l.contains("Host left:"), &["Ann", "Ben", "Cat"], 15.0)
            && wait_for(|| log(next).contains("taking over the room as its host"), 10.0),
    );
    let in_next = format!("back in a room: In {next}'s room");
    c.check("the others join the new host's room", every(&|l| l.contains(&in_next), &others, 30.0));
    c.check(
        "the race goes on in the new host's sea",
        wait_for(|| log(next).matches("sea: sending").count() >= 1, 15.0)
            && every(
                &|l| {
                    l.split_once("Host left:").is_some_and(|(_, after)| after.contains("sea: following the host's sea"))
                },
                &others,
                20.0,
            ),
    );
    sleep(1.0);
    screenshot(procs[others[0]].id(), &base.join("after-handover.png"));
    println!("screenshots in {}", base.display());
    for p in procs.values_mut() {
        kill(p);
    }
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Carry on from a saved race in a new room: the host got to stage 4 (index 3) with
/// 12,345 points and 2 lives, the other player to stage 2 with 777 points and 4 lives.
pub fn resume(folder: &Path) -> bool {
    let base = temp("ffmod-resume");
    close_leftovers(&base);
    let saves = [
        ("Host", "stage=3\nmode=0\nlives=2\nscore=12345\nkeeper2=2\nkeeper3=20000\nkeeper4=0\nstageName=Stage 4\n"),
        ("Ann", "stage=1\nmode=0\nlives=4\nscore=777\nkeeper2=2\nkeeper3=6000\nkeeper4=0\nstageName=Stage 2\n"),
    ];
    let dirs: BTreeMap<&str, _> = saves.iter().map(|(n, _)| (*n, base.join(n.to_lowercase()))).collect();
    for (i, (n, save)) in saves.iter().enumerate() {
        make_copy(folder, &dirs[n], if i == 0 { 0 } else { 870 }, 40);
        std::fs::write(dirs[n].join("ffmod.ini"), format!("[race]\n{save}")).unwrap();
    }
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start { how: "onlineGoSaved", ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann = start(&dirs["Ann"], Start { env: vec![("FFMOD_UNREADY", "1".into())], ..Start::new("join", "Ann") });
    let mut c = Checks::default();
    c.check(
        "a player can take back Ready (Cancel), and the host sees it",
        wait_for(
            || {
                let h = log("Host");
                let (Some(a), Some(b)) = (h.find("Ann is ready"), h.find("Ann is not ready")) else { return false };
                a < b && h[b..].contains("Ann is ready")
            },
            60.0,
        ),
    );
    c.check(
        "each game reads its saved race",
        wait_for(
            || {
                log("Host").contains("saved race: mode 0, stage 3 (Stage 4), score 12345, lives 2")
                    && log("Ann").contains("saved race: mode 0, stage 1 (Stage 2), score 777, lives 4")
            },
            40.0,
        ),
    );
    c.check(
        "the host's room offers Saved Race",
        wait_for(|| log("Host").contains("screen: config\\onlineLobbyHostSaved.xml"), 30.0),
    );
    if wait_for(|| log("Host").contains("auto: everyone is ready"), 40.0) {
        sleep(1.0);
        screenshot(host.id(), &base.join("lobby-saved.png"));
        screenshot(ann.id(), &base.join("lobby-ann.png"));
    }
    c.check(
        "both start the host's saved stage, each with their own score and lives",
        wait_for(
            || {
                log("Host").contains("resumed race: mode 0, stage 3, score 12345, lives 2")
                    && log("Ann").contains("resumed race: mode 0, stage 3, score 777, lives 4")
            },
            40.0,
        ),
    );
    let stage_played = |l: &str| -> String {
        let rest = l.rsplit("resumed race").next().unwrap_or("");
        rest.split_once("playing: ").map(|(_, s)| s.lines().next().unwrap_or("").to_string()).unwrap_or_default()
    };
    c.check(
        "Continue starts both, and both play the same stage",
        wait_for(|| !stage_played(&log("Host")).is_empty() && !stage_played(&log("Ann")).is_empty(), 40.0)
            && stage_played(&log("Host")) == stage_played(&log("Ann"))
            && log("Ann").contains("stage action: stageStart (from another player)"),
    );
    // Saved 12,345 and 777; a fish may have eaten a little by the time the line is logged.
    let score_line = |l: &str| l.lines().find(|x| x.contains("scores: mine")).unwrap_or("").to_string();
    let host_re = Regex::new(r"scores: mine 12[3-9]\d\d, Ann 7\d\d\b").unwrap();
    let ann_re = Regex::new(r"scores: mine 7\d\d, Host 12[3-9]\d\d\b").unwrap();
    c.check(
        "the scores carry on from the saved race",
        wait_for(|| host_re.is_match(&score_line(&log("Host"))) && ann_re.is_match(&score_line(&log("Ann"))), 30.0),
    );
    c.check(
        "the race is saved again as the resumed stage begins",
        wait_for(
            || {
                ["Host", "Ann"].iter().all(|n| {
                    log(n).rsplit("resumed race").next().unwrap_or("").contains("saved race: mode 0, stage 3 (")
                })
            },
            15.0,
        ),
    );
    sleep(1.0);
    screenshot(host.id(), &base.join("race-host.png"));
    screenshot(ann.id(), &base.join("race-ann.png"));
    println!("screenshots in {}", base.display());
    kill(&mut host);
    kill(&mut ann);
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Change the online name, fish colour and species on the Online screen.
pub fn name(folder: &Path) -> bool {
    const NAME: &str = "Captain Fin";
    const PICK: i32 = 7;
    let base = temp("ffmod-name");
    close_leftovers(&base);
    let d = base.join("player");
    make_copy(folder, &d, 0, 40);
    std::fs::write(d.join("ffmod.ini"), "[online]\nname=Old Name\n").unwrap();
    let mut c = Checks::default();
    // No FFMOD_NAME: the name comes from ffmod.ini.
    let mut p = start(
        &d,
        Start {
            env: vec![
                ("FFMOD_TYPE", NAME.into()),
                ("FFMOD_PICK", PICK.to_string()),
                ("FFMOD_PICK_SPECIES", "4".into()),
            ],
            ..Start::new("name", "")
        },
    );
    c.check(
        "the game starts with the saved name",
        wait_for(|| read_log(&d).contains("ffmod loaded: name=Old Name color=0"), 30.0),
    );
    c.check(
        "typing a name and picking a colour is kept",
        wait_for(|| read_log(&d).contains("auto: name and colour set"), 30.0)
            && read_log(&d).contains(&format!("name: {NAME}"))
            && read_log(&d).contains(&format!("color: {PICK} (Purple)")),
    );
    c.check(
        "the Online screen shows your fish in the colour and species picked (Leon: four clicks on the arrow)",
        wait_for(|| read_log(&d).contains("preview: Purple Leon fish"), 10.0),
    );
    sleep(1.0);
    screenshot(p.id(), &base.join("online.png"));
    let ini = std::fs::read_to_string(d.join("ffmod.ini")).unwrap_or_default();
    c.check(
        "ffmod.ini has the new name, colour and species",
        ini.lines().any(|l| l == format!("name={NAME}"))
            && ini.lines().any(|l| l == format!("color={PICK}"))
            && ini.lines().any(|l| l == "species=4"),
    );
    let l = read_log(&d);
    let between = l
        .split_once("action: onlineName")
        .map(|(_, r)| r.split("action: onlineColor").next().unwrap_or(""))
        .unwrap_or("");
    c.check("typing the name sets off nothing else in the game", !between.contains("action:"));
    kill(&mut p);
    let _ = std::fs::remove_file(d.join("ffmod.log"));
    let mut p = start(&d, Start::new("none", ""));
    c.check(
        "a restarted game reads them back",
        wait_for(|| read_log(&d).contains(&format!("ffmod loaded: name={NAME} color={PICK} species=4")), 30.0),
    );
    kill(&mut p);
    println!("screenshot in {}", base.display());
    !c.failed()
}

/// Look at the widescreen patch on every kind of stage.
pub fn screens(folder: &Path) -> bool {
    const STAGES: [(&str, &str); 6] = [
        ("Barracuda", "tour"),              // BigRidge, 1280 x 960
        ("MeltingPot", "tour"),             // DeepSea
        ("DuckAndCover", "tour"),           // LostCity
        ("Boom", "tour"),                   // PotteryCave
        ("BubbleBubble", "tour"),           // StarFish
        ("SmallFishSmallPond", "timetour"), // SunkenTreasure, Time Attack
    ];
    let base = temp("ffmod-screens");
    close_leftovers(&base);
    let mut c = Checks::default();
    for (path, mode) in STAGES {
        let d = base.join(path);
        make_copy(folder, &d, 0, 40);
        // Make this stage the copy's first one (only the copy's archive is changed).
        let arc = d.join("FFArchive.saf");
        let mut a = Archive::load(&arc).unwrap();
        let name = "config/stages/stagemanifest.xml";
        let text = a.text(name).unwrap().replacen("path=\"SmallFishSmallPond\"", &format!("path=\"{path}\""), 1);
        a.put_text(name, &text);
        a.save(&arc).unwrap();
        let mut p = start(&d, Start::new(mode, "Tour"));
        let log = || read_log(&d);
        let mut ok = wait_for(|| log().contains("tour: stage start screen"), 30.0);
        sleep(3.0);
        screenshot(p.id(), &base.join(format!("{path}-1-start.png")));
        ok = ok && wait_for(|| log().contains("tour: playing"), 30.0);
        let shot = base.join(format!("{path}-2-playing.png"));
        screenshot(p.id(), &shot);
        ok = ok && wait_for(|| log().contains("tour: paused"), 15.0);
        sleep(2.0);
        screenshot(p.id(), &base.join(format!("{path}-3-paused.png")));
        c.check(&format!("{path} ({mode}) fills the screen"), ok && !black_sides(&shot));
        kill(&mut p);
        sleep(1.0);
    }
    println!("screenshots in {}", base.display());
    !c.failed()
}

/// Black bars are pure black; a dark backdrop (DeepSea) is not. Look at each side.
fn black_sides(png: &Path) -> bool {
    let Ok(im) = image::open(png) else { return true };
    let im = im.to_luma8();
    let (w, h) = (im.width(), im.height());
    for x in [2, w - 3] {
        let band: Vec<u8> = (h / 4..h - 60).step_by(8).map(|y| im.get_pixel(x, y)[0]).collect();
        if band.iter().filter(|&&v| v <= 1).count() as f64 > band.len() as f64 * 0.9 {
            return true;
        }
    }
    false
}

/// Take the Game Options bubble apart the way the Online bubble is made (letters cut out,
/// label painted out), set "Game" and "Options" back with the artist's spacing, and
/// compare the result with the game's file pixel by pixel.
pub fn bubble(folder: &Path) -> bool {
    use ffpatch::bubble::*;
    use ffpatch::img::Img;
    let orig = folder.join("FFArchive.saf.orig");
    let a = Archive::load(&if orig.exists() { orig } else { folder.join("FFArchive.saf") }).unwrap();
    // The gaps between the letters' fill in the game's own label.
    let game: (&[&str], f64, i64, &[i64]) = (&["G", "a", "m", "e"], (26.0 + 72.0) / 2.0, BASE_GAME, &[1, 3, 2]);
    let options: (&[&str], f64, i64, &[i64]) =
        (&["O", "p", "t", "i:Options", "o", "n:Options", "s"], (18.0 + 80.0) / 2.0, BASE_OPTIONS, &[2, 3, 3, 3, 2, 1]);
    // The image as seen on the menu, over the sea colour.
    let on_sea = |p: [f32; 4]| {
        let al = p[3] / 255.0;
        [p[0] * al + 30.0 * (1.0 - al), p[1] * al + 70.0 * (1.0 - al), p[2] * al + 160.0 * (1.0 - al)]
    };
    let mut c = Checks::default();
    for state in ["normal", "high"] {
        let original = Img::decode(a.get(&path(OPTIONS, state)).unwrap()).unwrap();
        let b = Bubble::new(&a, state).unwrap();
        let (o, h) = sources(&a, state).unwrap();
        let lib = letters(&o, &h);
        let mut out = b.empty.clone();
        for (spelling, centre, base, gaps) in [game, options] {
            let word: Vec<_> = spelling.iter().map(|k| &lib[k]).collect();
            out = compose(&out, &word, centre, base, Some(gaps));
        }
        let rebuilt = Img::decode(&out.png()).unwrap();
        let mut off = 0;
        let mut largest = 0f32;
        for (p, q) in rebuilt.px.iter().zip(&original.px) {
            let (p, q) = (on_sea(*p), on_sea(*q));
            let d = (0..3).map(|i| (p[i] - q[i]).abs()).fold(0f32, f32::max);
            largest = largest.max(d);
            if d > 2.0 {
                off += 1;
            }
        }
        println!("{state}: {off} of {} pixels differ by more than 2 (largest {largest:.1})", rebuilt.px.len());
        c.check(&format!("the rebuilt Game Options bubble ({state}) matches the game's"), off == 0);
    }
    !c.failed()
}

/// Install and restore in a scratch copy of the game folder: the patcher backs up the
/// game's files, adds cnc-ddraw when the game has none (and keeps a player's own), and
/// --restore puts everything back.
pub fn install(folder: &Path) -> bool {
    let base = temp("ffmod-install");
    let _ = std::fs::remove_dir_all(&base);
    let me = std::env::current_exe().unwrap();
    let ffpatch = me.with_file_name("ffpatch.exe");
    let bundled = std::fs::read(me.parent().unwrap().join("cnc-ddraw").join("ddraw.dll"))
        .or_else(|_| std::fs::read(folder.join("Patches").join("bin").join("cnc-ddraw").join("ddraw.dll")))
        .unwrap_or_default();
    let mut c = Checks::default();
    let fresh = |d: &Path| {
        std::fs::create_dir_all(d).unwrap();
        for f in ["FeedingFrenzy.exe", "FFArchive.saf"] {
            std::fs::copy(folder.join(format!("{f}.orig")), d.join(f)).unwrap();
        }
    };
    let run = |args: &[&Path]| -> String {
        let out = std::process::Command::new(&ffpatch).args(args).output().expect("run ffpatch.exe");
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let same = |a: &Path, b: &Path| std::fs::read(a).ok() == std::fs::read(b).ok();

    let d = base.join("clean");
    fresh(&d);
    let out = run(&[&d]);
    c.check(
        "the patcher patches a game folder and backs up its files",
        out.contains("Patched:") && d.join("FFArchive.saf.orig").exists(),
    );
    c.check(
        "it adds cnc-ddraw with its own settings when the game has none",
        out.contains("Added cnc-ddraw")
            && !bundled.is_empty()
            && std::fs::read(d.join("ddraw.dll")).ok() == Some(bundled.clone())
            && std::fs::read_to_string(d.join("ddraw.ini"))
                .is_ok_and(|t| t.contains("fullscreen=true") && t.contains("maintas=true")),
    );
    c.check("patching again keeps it", run(&[&d]).contains("Kept the ddraw.dll"));
    let out = run(&[Path::new("--restore"), &d]);
    c.check(
        "--restore puts the game's files back and takes cnc-ddraw away",
        out.contains("cnc-ddraw removed")
            && same(&d.join("FeedingFrenzy.exe"), &folder.join("FeedingFrenzy.exe.orig"))
            && same(&d.join("FFArchive.saf"), &folder.join("FFArchive.saf.orig"))
            && !d.join("ddraw.dll").exists()
            && !d.join("ddraw.ini").exists(),
    );

    let d = base.join("own");
    fresh(&d);
    std::fs::write(d.join("ddraw.dll"), b"a player's own ddraw.dll").unwrap();
    std::fs::write(d.join("ddraw.ini"), "[ddraw]\nfullscreen=false\n").unwrap();
    run(&[&d]);
    run(&[Path::new("--restore"), &d]);
    c.check(
        "a player's own ddraw.dll and settings are left alone",
        std::fs::read(d.join("ddraw.dll")).ok().as_deref() == Some(&b"a player's own ddraw.dll"[..])
            && std::fs::read_to_string(d.join("ddraw.ini")).is_ok_and(|t| t.contains("fullscreen=false")),
    );
    let _ = std::fs::remove_dir_all(&base);
    !c.failed()
}

/// Play a stage as every species a player can pick: the game builds the fish with that
/// species' art and body, plays on, and the fish is drawn (screenshots in %TEMP%).
pub fn species(folder: &Path) -> bool {
    let base = temp("ffmod-species");
    close_leftovers(&base);
    let mut c = Checks::default();
    for (i, name) in SPECIES_NAMES.iter().enumerate().skip(1) {
        let d = base.join(format!("species{i}"));
        make_copy(folder, &d, 0, 40);
        let env = vec![("FFMOD_SPECIES", i.to_string())];
        let mut p = start(&d, Start { players: 1, color: Some(0), env, ..Start::new("host", "Solo") });
        let log = || read_log(&d);
        let built =
            wait_for(|| log().contains("playing: "), 50.0) && log().contains(&format!("your fish: As drawn {name}"));
        let body = log().contains("your fish's body:");
        sleep(5.0); // play on for a while with that body
        let alive = p.try_wait().ok().flatten().is_none();
        screenshot(p.id(), &base.join(format!("{i}-{}.png", name.replace('.', ""))));
        c.check(&format!("a stage plays with {name} as your fish"), built && body && alive);
        kill(&mut p);
    }
    println!("screenshots in {}", base.display());
    !c.failed()
}

/// The shared sea: a host and a player race; the player's sea shows the host's fish
/// (the same fish in play, where the host's are), and a fish the player eats is gone from
/// the host's sea too.
pub fn sea(folder: &Path) -> bool {
    let base = temp("ffmod-sea");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start::new("host", "Host"));
    sleep(3.0);
    let mut ann = start(&dirs["Ann"], Start::new("join", "Ann"));
    let mut c = Checks::default();
    c.check(
        "both stages are running",
        wait_for(|| log("Host").contains("playing: ") && log("Ann").contains("playing: "), 90.0),
    );
    c.check("the host sends its sea", wait_for(|| log("Host").contains("sea: sending"), 15.0));
    c.check(
        "the player's game follows it and brings the host's fish into play",
        wait_for(|| log("Ann").contains("sea: following the host's sea") && log("Ann").contains("sea: brought"), 15.0),
    );
    // The same fish in play in both seas (a fish or two may be on its way in or out).
    let in_play = |l: &str| -> Option<std::collections::BTreeSet<String>> {
        let line = l.lines().rev().find(|x| x.contains("sea: in play here"))?;
        let inside = line.split('[').nth(1)?.trim_end_matches(']');
        Some(inside.split_whitespace().map(String::from).collect())
    };
    // Each game logs its sea every two seconds, not at the same moment, and a fish eaten or
    // spawned in between makes two snapshots differ: compare them until they agree.
    sleep(4.0);
    let mut seen = (0, 0, 0);
    let same = wait_for(
        || {
            let (h, a) = (in_play(&log("Host")).unwrap_or_default(), in_play(&log("Ann")).unwrap_or_default());
            let common = h.intersection(&a).count();
            seen = (h.len(), a.len(), common);
            !h.is_empty() && common + 2 >= h.len().max(a.len())
        },
        15.0,
    );
    println!("  host's sea {} fish, player's {}, {} the same", seen.0, seen.1, seen.2);
    c.check("both seas have the same fish in play", same);
    c.check(
        "the host's fish see the other player too (chase or flee their stand-in)",
        wait_for(|| log("Host").contains("reacts to Ann at distance"), 40.0),
    );
    screenshot(host.id(), &base.join("host.png"));
    screenshot(ann.id(), &base.join("ann.png"));
    // The player swims around eating; what they eat leaves the host's sea.
    swim_mouse(ann.id(), 20.0);
    c.check(
        "a fish the player eats is gone from the host's sea too",
        wait_for(|| log("Host").contains("was eaten by another player"), 10.0),
    );
    screenshot(host.id(), &base.join("host-after.png"));
    screenshot(ann.id(), &base.join("ann-after.png"));
    // The host leaves: the player's game goes back to its own fish, and they keep coming.
    kill(&mut host);
    c.check(
        "when the host's sea stops, the player's game spawns its own fish again",
        wait_for(|| log("Ann").contains("this game's own fish again"), 15.0) && {
            // A fish in play that was not in play when the host left: spawned by this game.
            let slots = |l: &str| -> Vec<std::collections::BTreeSet<String>> {
                l.lines()
                    .filter_map(|x| x.split('[').nth(1))
                    .map(|s| s.trim_end_matches(']').split_whitespace().map(String::from).collect())
                    .collect()
            };
            let before = log("Ann");
            let (old, _) = before.rsplit_once("this game's own fish again").unwrap();
            let last_before = slots(old).pop().unwrap_or_default();
            wait_for(
                || {
                    let now = log("Ann");
                    let tail = now.rsplit("this game's own fish again").next().unwrap_or("");
                    slots(tail).iter().any(|s| s.iter().any(|f| !last_before.contains(f)))
                },
                20.0,
            )
        },
    );
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Players eating each other: the host plays an Orca (bigger) and swims its mouth onto the
/// other player's Angel (FFMOD_CHASE); the host gets the points and the Angel is eaten in
/// its own game (a life lost, unless it is still invincible from the stage start).
pub fn bite(folder: &Path) -> bool {
    let base = temp("ffmod-bite");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let env = vec![("FFMOD_SPECIES", "5".to_string()), ("FFMOD_CHASE", "1".to_string())];
    let mut host = start(&dirs["Host"], Start { env, ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann =
        start(&dirs["Ann"], Start { env: vec![("FFMOD_SPECIES", "1".to_string())], ..Start::new("join", "Ann") });
    let mut c = Checks::default();
    c.check(
        "both stages are running",
        wait_for(|| log("Host").contains("playing: ") && log("Ann").contains("playing: "), 90.0),
    );
    c.check("the bigger fish bites the other player", wait_for(|| log("Host").contains("bit Ann"), 30.0));
    c.check(
        "the other player's game runs the death for its fish",
        wait_for(|| log("Ann").lines().any(|l| l.contains("eaten by Host") && !l.contains("(no:")), 40.0),
    );
    c.check(
        "the eater gets the points only for a kill (not while the other is invincible)",
        wait_for(|| log("Host").contains("you ate Ann"), 10.0)
            && log("Host").matches("you ate Ann").count()
                == log("Ann").lines().filter(|l| l.contains("eaten by Host") && !l.contains("(no:")).count(),
    );
    sleep(1.0);
    sleep(1.0);
    screenshot(host.id(), &base.join("host.png"));
    screenshot(ann.id(), &base.join("ann.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// The host's fish react to the other player as they do to the host: Ann keeps still, and
/// the host's shrimp, which flee players (their react rules), swim away from her.
pub fn chase(folder: &Path) -> bool {
    let base = temp("ffmod-chase");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start::new("host", "Host"));
    sleep(3.0);
    let mut ann = start(&dirs["Ann"], Start::new("join", "Ann"));
    let mut c = Checks::default();
    c.check(
        "both stages are running",
        wait_for(|| log("Host").contains("playing: ") && log("Ann").contains("playing: "), 90.0),
    );
    let line = Regex::new(r"sea: fish (\S+) reacts to Ann at distance (\d+)").unwrap();
    let fleeing = || {
        // Per fish, its distances a second apart; a fish 150 pixels or more further from
        // her within three of them.
        let mut seen: BTreeMap<String, Vec<f32>> = BTreeMap::new();
        for c in line.captures_iter(&log("Host")) {
            seen.entry(c[1].to_string()).or_default().push(c[2].parse().unwrap());
        }
        seen.values().any(|d| d.windows(3).any(|w| w[2] - w[0] >= 150.0))
    };
    c.check("the host's fish flee the other player, as they flee the host", wait_for(fleeing, 60.0));
    sleep(1.0);
    screenshot(host.id(), &base.join("host.png"));
    screenshot(ann.id(), &base.join("ann.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Chat: once racing, Ann presses T, types a message and Enter (as key presses); it shows
/// in the host's game, in her name, and the typing does not reach her game.
pub fn chat(folder: &Path) -> bool {
    let base = temp("ffmod-chat");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start::new("host", "Host"));
    sleep(3.0);
    let say = "Hello from Ann, pass the shrimp";
    let env = vec![("FFMOD_SAY", say.to_string()), ("FFMOD_SAY_CANCEL", "never mind".to_string())];
    let mut ann = start(&dirs["Ann"], Start { env, ..Start::new("join", "Ann") });
    let mut c = Checks::default();
    if wait_for(|| log("Host").contains("start screen: Waiting here: You, Ann"), 60.0) {
        sleep(0.5);
        screenshot(host.id(), &base.join("start-screen.png"));
    }
    c.check(
        "both stages are running",
        wait_for(|| log("Host").contains("playing: ") && log("Ann").contains("playing: "), 90.0),
    );
    c.check(
        "on the start screen, each sees the other waiting there too",
        log("Host").contains("start screen: Waiting here: You, Ann")
            && log("Ann").contains("start screen: Waiting here: You, Host"),
    );
    c.check(
        "the message shows in the other player's game",
        wait_for(|| log("Host").contains(&format!("chat: Ann: {say}")), 15.0),
    );
    c.check(
        "a message dropped with Esc goes nowhere",
        !log("Host").contains("never mind") && !log("Ann").contains("chat: Ann: never mind"),
    );
    c.check("and in the sender's own", log("Ann").contains(&format!("chat: Ann: {say}")));
    let after = log("Ann");
    let typed = after.rsplit("playing: ").next().unwrap_or("");
    c.check(
        "typing it set off nothing in the sender's game",
        !typed.lines().any(|l| l.contains("action:") && !l.contains("chat")),
    );
    screenshot(host.id(), &base.join("host.png"));
    screenshot(ann.id(), &base.join("ann.png"));
    // Ann swims while her bubble is up: it must go with her fish.
    swim_mouse(ann.id(), 2.5);
    screenshot(ann.id(), &base.join("ann-moved.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// The host's pause holds everyone: the host pauses a few seconds into the race, the other
/// player's game pauses too (and its Resume waits); the host resumes, and so does the other.
pub fn pause(folder: &Path) -> bool {
    let base = temp("ffmod-pause");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host =
        start(&dirs["Host"], Start { env: vec![("FFMOD_PAUSE", "4,12".into())], ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann =
        start(&dirs["Ann"], Start { env: vec![("FFMOD_TRY_RESUME", "1".into())], ..Start::new("join", "Ann") });
    let mut c = Checks::default();
    c.check(
        "both stages are running",
        wait_for(|| log("Host").contains("playing: ") && log("Ann").contains("playing: "), 90.0),
    );
    c.check("the host pauses", wait_for(|| log("Host").contains("paused here"), 20.0));
    c.check(
        "the other player's game pauses too",
        wait_for(|| log("Ann").contains("paused by the host") && log("Ann").contains("paused here"), 10.0),
    );
    c.check(
        "while the host is paused, the other player's Resume is refused (and their game stays paused)",
        wait_for(|| log("Ann").contains("resume refused"), 10.0)
            && log("Ann")
                .split_once("resume refused")
                .is_some_and(|(_, after)| !after.lines().take(3).any(|l| l.contains("resumed here"))),
    );
    sleep(1.0);
    screenshot(ann.id(), &base.join("ann-paused.png"));
    c.check(
        "when the host resumes, the other player's game resumes",
        wait_for(
            || {
                log("Host").contains("resumed here")
                    && log("Ann").contains("resumed by the host")
                    && log("Ann").contains("resumed here")
            },
            20.0,
        ),
    );
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Joining a race already on: the host races alone, Ann joins the room later and is sent
/// straight to the host's stage, and plays it in the host's sea.
pub fn latejoin(folder: &Path) -> bool {
    let base = temp("ffmod-latejoin");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start { players: 1, ..Start::new("host", "Host") });
    let mut c = Checks::default();
    c.check("the host races alone", wait_for(|| log("Host").contains("playing: "), 60.0));
    let mut ann = start(&dirs["Ann"], Start::new("join", "Ann"));
    c.check(
        "a player who joins now is sent to the host's stage",
        wait_for(
            || log("Host").contains("Ann joined mid-race") && log("Ann").contains("joined the race at stage 0"),
            60.0,
        ),
    );
    // On the start screen she clicks Continue (the test plays her click).
    c.check(
        "she plays the host's stage, in the host's sea",
        wait_for(
            || log("Ann").contains("playing: Stage 1") && log("Ann").contains("sea: following the host's sea"),
            60.0,
        ),
    );
    screenshot(ann.id(), &base.join("ann.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// A player's connection drops mid-race (as a network blip would): the host is still
/// there, so they join it again, rather than taking over and splitting the room.
pub fn blip(folder: &Path) -> bool {
    let base = temp("ffmod-blip");
    close_leftovers(&base);
    let names = ["Host", "Ann", "Ben"];
    let dirs: BTreeMap<&str, _> = names.iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    for (i, n) in names.iter().enumerate() {
        make_copy(folder, &dirs[n], if i == 0 { 0 } else { 700 + 80 * i as i32 }, 40 + 60 * i as i32);
    }
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start { players: 3, ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann = start(&dirs["Ann"], Start { env: vec![("FFMOD_DROP_AT", "4".into())], ..Start::new("join", "Ann") });
    sleep(1.0);
    let mut ben = start(&dirs["Ben"], Start::new("join", "Ben"));
    let mut c = Checks::default();
    c.check("all three race", wait_for(|| names.iter().all(|n| log(n).contains("playing: ")), 90.0));
    c.check("Ann's connection drops", wait_for(|| log("Ann").contains("auto: dropping the connection"), 30.0));
    c.check(
        "the host is still there, so she joins it again (no takeover, no second room)",
        wait_for(|| log("Ann").contains("back in a room: In Host's room"), 20.0)
            && !log("Ann").contains("taking over")
            && !log("Ben").contains("left:"),
    );
    c.check(
        "she races on in the host's sea",
        wait_for(
            || {
                log("Ann")
                    .split_once("Lost the connection")
                    .is_some_and(|(_, a)| a.contains("sea: following the host's sea"))
            },
            15.0,
        ),
    );
    kill(&mut host);
    kill(&mut ann);
    kill(&mut ben);
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

/// Rooms of another version: the host speaks an older room version (FFMOD_PROTO=7); the
/// player still sees the room, marked "other version", and does not join it.
/// A player in a room clicks Edit, changes their name, fish colour and species, and goes
/// back: the host gets all three at once, and the player is still in the room and ready.
pub fn edit(folder: &Path) -> bool {
    let base = temp("ffmod-edit");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    // Three players expected, so the host waits rather than starting the race.
    let mut host = start(&dirs["Host"], Start { players: 3, ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann =
        start(&dirs["Ann"], Start { env: vec![("FFMOD_EDIT", "Annie|4|2".into())], ..Start::new("join", "Ann") });
    let mut c = Checks::default();
    c.check("the player joins the room and is ready", wait_for(|| log("Host").contains("Ann is ready"), 50.0));
    c.check(
        "Edit in the room opens the name, colour and species screen",
        wait_for(|| log("Ann").contains("screen: config\\onlineProfile.xml"), 15.0),
    );
    sleep(2.0);
    screenshot(ann.id(), &base.join("edit.png"));
    c.check(
        "the host gets the new name, colour and species",
        wait_for(|| log("Host").contains("changed their fish: now Annie, colour 4, species 2"), 15.0),
    );
    c.check(
        "Back returns the player to the room, still ready",
        wait_for(
            || {
                log("Ann")
                    .split_once("screen: config\\onlineProfile.xml")
                    .is_some_and(|(_, after)| after.contains("screen: config\\onlineLobbyReady.xml"))
            },
            10.0,
        ) && !log("Host").contains("Ann is not ready"),
    );
    sleep(1.0);
    screenshot(host.id(), &base.join("host-room.png"));
    screenshot(ann.id(), &base.join("room.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshots in {}", base.display());
    if c.failed() {
        dump_logs(&dirs);
    }
    !c.failed()
}

pub fn version(folder: &Path) -> bool {
    let base = temp("ffmod-version");
    close_leftovers(&base);
    let dirs: BTreeMap<&str, _> = ["Host", "Ann"].iter().map(|n| (*n, base.join(n.to_lowercase()))).collect();
    make_copy(folder, &dirs["Host"], 0, 40);
    make_copy(folder, &dirs["Ann"], 870, 40);
    let log = |n: &str| read_log(&dirs[n]);
    let mut host = start(&dirs["Host"], Start { env: vec![("FFMOD_PROTO", "7".into())], ..Start::new("host", "Host") });
    sleep(3.0);
    let mut ann = start(&dirs["Ann"], Start::new("join", "Ann"));
    let mut c = Checks::default();
    c.check("the player sees the other version's room", wait_for(|| log("Ann").contains("rooms listed: 1"), 40.0));
    sleep(1.0);
    screenshot(ann.id(), &base.join("rooms.png"));
    c.check(
        "and does not join it",
        wait_for(|| log("Ann").contains("not joining Host's room: room version 7"), 20.0)
            && !log("Ann").contains("net: In Host's room"),
    );
    sleep(0.5);
    screenshot(ann.id(), &base.join("rooms-told.png"));
    kill(&mut host);
    kill(&mut ann);
    println!("screenshot in {}", base.display());
    !c.failed()
}
