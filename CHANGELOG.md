# Changelog

## 0.17.0
- **Edit** in the room: change your name, fish colour and species without leaving it. The others see the change at once, in the room and in the race (your own fish takes its new look from the next stage).
- Rooms of 0.16 and older show as "other version" (the room talks one more message).
- `fftest edit` checks it.
- Test copies of the game no longer move or lock the PC's mouse (the game puts the mouse on your fish and keeps it in its window; a test copy now does neither), and `fftest sea` compares the two seas until they agree rather than once.

## 0.16.4
- The room's Ready and Cancel buttons are lettered in the game's button font, like Back: the font gets the l and y it lacked, cut from its own k and v.
- fftest steers the test games' fish without the PC's mouse (they read a stand-in point instead) and no longer pulls their windows to the front.
- A README for players, with fresh screenshots.

## 0.16.3
- The patcher exe has an icon: the game folder's icon with a MOD badge (`bin/icon/make_icon.py` makes it; `crates/ffpatch/build.rs` puts it in the exe without a resource compiler).

## 0.16.2
- Fixed: a game started while another window had the focus could stay on a black screen for good. Its message loop asks whether a message waits, then takes it; through cnc-ddraw the message was sometimes gone by then, and the game waited for the next one, which a window in the background with no input never gets. The message is now taken without waiting.
- `fftest online` names a game stuck starting up, rather than failing every check after it.

## 0.16.1
- Fixed: every game in a room could quit at once when the race began. A Continue sent while the sender's stage was still loading was run by the other games before theirs had loaded, which ends the game. A Continue now only goes out, and is only followed, once the stage's start screen is up.
- The Online screen shows the patches' version at its bottom left, so players can check they run the same release.
- fftest: `online` checks the handover goes to whoever really joined first (they join at the same moment), `sea` gives the fish longer to meet the other player, and fftest says when the game folder's `ffmod.dll` is not the one built next to it.

## 0.16.0
- A player whose connection drops for a moment while the host is still there joins the same room again, instead of taking it over and splitting the room.
- The rooms list shows rooms of another patch version as "other version", with a line under the rows saying to update; they are not joined.
- `fftest blip` and `fftest version` check those; `fftest pause` also checks a player's Resume waits for the host, and `fftest chat` that a message dropped with Esc goes nowhere.
- The DLL's code is split into modules (body, chat, screens, race, bites, pause, autopilot); nothing changes in the game.

## 0.15.0
- The room outlives its host: when the host leaves (or their game or PC goes), the player who joined first takes over as host and the others join them by themselves, within about two seconds. A race goes on: the new host's game runs the shared sea.
- The player list carries each player's address for that (rooms of 0.14 and older no longer show up).
- `fftest online` checks the handover: the first to have joined takes over, the others rejoin, and their seas follow the new host's.

## 0.14.1
- Fixed: in a shared sea, a fish that another fish ate in one player's game was taken out of everyone's sea, as if that player had eaten it. Now only the fish a player's own fish eats (its eat, PlayerFish +0x160, is watched) leave the host's sea; one eaten by another fish in that game only comes back after a moment, as it is still in the host's sea.

## 0.14.0
- Joining a race already on: a player who joins a room while the host races is sent straight to the host's stage (with a fresh score), and Continue puts them in the shared sea.
- `fftest latejoin` checks it.

## 0.13.1
- On a stage's start screen, a line under Continue shows who waits there with you and who is still racing (and on which stage), so you can wait for them: Continue starts everyone waiting there.
- `fftest chat` also checks each player sees the other waiting on the start screen.

## 0.13.0
- The room shows each player's fish, in their species and colour, beside their name.
- Ok is now Ready, and a Cancel button takes Ready back (the host sees it).
- The host's pause holds everyone: when the host's pause screen opens, every player's game pauses, their Resume waits, and they go on when the host resumes.
- Fixed: the other players' fish (and the speech bubbles) were drawn too high on stages that scroll up and down, and your own bubble did not follow your fish. A fish's place is the top-left of its picture under the score bar; they are now placed by the game's own camera.
- Fixed: in a room, New Game opened the stage chooser for players who had reached later stages; the room's New Game and Time Attack now start the first stage for everyone.
- Rooms of 0.12 and older no longer show up.
- `fftest pause` checks the host's pause and resume reach the other player; `fftest resume` also checks Cancel.

## 0.12.1
- The "Online: N players in X's room" line at the bottom of the screen is gone; the bottom line shows only while joining a room or when its connection is lost.
- A speech bubble stays below the score bar.

## 0.12.0
- Chat: press T in a room (in the room or racing), type, Enter: the message shows for everyone at the bottom left, in the sender's colour, and in a speech bubble over the sender's fish. Esc drops it; the game does not see the keys meanwhile.
- `fftest chat` checks a message typed mid-race shows in both games.
- The host's log names each fish reacting to a player, with its distance; `fftest chase` checks the host's fish flee a still player.

## 0.11.0
- The host's fish see every player: in the host's game each other player has an invisible stand-in fish labelled as a player, with their size and place, so the fish chase and flee every player as they do the host. Everyone's sea shows them doing it, and a fish that catches a player there eats them in their own game.
- A stand-in neither eats nor is eaten by the host's own fish (players eat each other through their bites).
- Each fish's size is sent along with its place (rooms of 0.10 and older no longer show up).
- `fftest sea` checks the host's fish react to the other player.

## 0.10.2
- Fixed: when the host's sea stops coming (the host left the room, or is on another stage), a player's game goes back to its own fish within 1.5 seconds. Before, its fish stopped spawning for the rest of the stage.
- `fftest sea` also checks a player's game spawns its own fish again when the host leaves.

## 0.10.1
- Fixed: in a shared sea, a player's stage could end early ("Stage complete!") with nothing left to eat. Their spawners were switched off in a way the game also reads as "finished"; now only their spawn timers are held off.
- The fish in the other players' seas swim smoothly: they move at the host's fish's speed between updates instead of twitching.
- Rooms of 0.9 and older no longer show up for 0.10 games (and the other way round): their seas could not be shared.

## 0.10.0
- Shared sea, first version: in a room the host's game runs the fish and every other player's sea shows the same fish in the same places (their own spawners are switched off). A fish eaten in any game is gone from every sea.
- Players eat each other: a fish at least 20% bigger than another player's eats it when its mouth reaches it. The eaten player's game runs the game's own death (a life lost and a respawn; no bite while invincible or shielded), and the eater gets 100 points once that happens. A player can be bitten again after 3 seconds.
- `fftest bite` checks a bigger fish eating another player.
- `fftest sea` checks two games share their fish and eaten fish.
- `FFMOD_DUMP=1` logs the stage's fish and spawners (a development aid).

## 0.9.0
- Fish species: arrows beside the Online screen's fish pick the stage's own fish or any of the game's seven player fish (Angel, Eddie, J.D., Leon, Orca, and the unused Spike and Max), saved in `ffmod.ini`. In a room your fish gets that species' art, mouth, hit box and eating frames (the stage's speed stays), and the others see it as that species.
- The online protocol carries each player's species (rooms of 0.8 and older no longer show up).
- `fftest species` plays a stage as every species.
- Releases: one exe (`FeedingFrenzyPatches-vX.Y.Z.exe`) to put in the game folder and run, with `ffmod.dll` and cnc-ddraw inside it. It says what it did and waits for Enter when started with a double-click. GitHub Actions builds and publishes a release for every `vX.Y.Z` tag, and checks every push.
- The prebuilt files are no longer kept in `bin/` (only cnc-ddraw, which goes into the patcher).

## 0.8.0
- The Online screen shows your fish swimming beside the buttons, in the colour picked and with your name over it.
- cnc-ddraw 7.1.0 (MIT) is bundled in `bin/cnc-ddraw`: the patcher adds it with settings for a sharp borderless fullscreen picture when the game has no `ddraw.dll`, keeps a player's own, and `--restore` takes it away again.
- `fftest install` checks patching and restoring a scratch game folder.

## 0.7.0
- Everything is Rust now (1.100, edition 2024): `ffpatch.exe` replaces the Python tools, `ffmod.dll` is the same DLL rewritten, and `fftest.exe` runs the tests. Players no longer need Python: `bin/` has ready-built copies.
- The patched game is the same: the patcher builds the same XML, exe bytes and art (the Online bubble within a few levels on a few pixels, the HUD bar within 3 levels from a different JPEG decoder), and the DLL speaks the same protocol.
- `cargo test` checks the archive reader and writer.

## 0.6.0
- Name and fish colour: the Online screen has a name box (click it, type, Enter) and nine colours (the first keeps the fish as drawn). Both are kept in `ffmod.ini`.
- Your fish is your colour in your own game (the game's own colour filter, given our tint) and in everyone else's, and names are written in their player's colour in the room, over the fish and in the standings.
- The online protocol carries each player's colour; rooms from older versions no longer show up (and the other way round), so everyone needs this version.
- `tools/test_name.py` checks typing the name and picking a colour; `tools/test_online.py` checks every fish is drawn in its player's colour.

## 0.5.0
- Saved races: each player's game saves the stage, score and lives as each online stage begins (`ffmod.ini`, `[race]`). The host's room then offers Saved Race next to New Game and Time Attack, and everyone starts the host's saved stage with their own saved score and lives. Players see their own saved race in the room.
- A Continue that arrives while a player's stage is still loading is followed once that stage's start screen is up (slow PCs no longer miss the start).
- `tools/test_resume.py` checks carrying on from saved races.

## 0.4.0
- Online rooms for up to 5 players. Create opens a room; Connect shows the rooms list (every room on your networks, with its player count, full or racing), and a click joins one. The address in `ffmod.ini` is asked too.
- The room shows who is in it. Players click Ok when ready; the host sees who is and starts the race with Go under New Game or Time Attack. Back leaves the room, or closes it for the host. Online while in a room returns to it.
- Racing: every other player's fish is drawn in your ocean, and the standings (everyone's score, best first, with their stage when it differs) are shown under the bar. Continue on a stage's start screen starts everyone waiting there.
- A sixth player is told the room is full; everyone sees players join and leave, and when the host closes the room.
- The host passes everything on (one TCP connection per player); rooms are found with a UDP question to every network's broadcast address.
- `tools/test_online.py` plays a full room with six copies of the game.

## 0.3.0
- Online play: the Online bubble opens an Online screen (in the style of Game Options) with Create, Connect, End and Back. The guest finds the host on the network by itself, or connects to the address in `ffmod.ini`.
- When connected, the host's New Game or Time Attack starts both games; a stage's Continue starts both when both are on that stage's start screen.
- Each player sees the other's fish swimming in their ocean (the game's own fish art and its swim, turn and eat animations, see-through, with their name) and their score, and which stage they are on when it differs.
- `ffmod.dll` (C++) is loaded by the patched exe; a built copy is in `bin/`.
- The logo the game draws over its screens is centred on the wide screen.
- `tools/test_online.py` plays both sides of an online game on one PC; `tools/test_screens.py` checks every backdrop, Time Attack and the pause screen.

## 0.2.0
- Widescreen: the game draws 854 × 480 and fills a 16:9 screen. Stages of 800 × 600 are scaled up as a whole to the new width (1280-wide stages already fit), the menu shows the whole ocean behind it, menus and pop-ups are centred, and the HUD bar is widened with its own pattern.
- `tools/patch.py` replaces `tools/patch_menu.py`; it also patches `FeedingFrenzy.exe` (backed up to `FeedingFrenzy.exe.orig`).
- The Online label is built from letters cut out of the game's own bubbles; `tools/check_bubble.py` rebuilds Game Options the same way and matches the game's file pixel for pixel.

## 0.1.0
- Online bubble on the main menu, left of Game Options, with the hover glow. Its label is made of letters cut from the game's own bubbles, so it uses the same typeface. It does nothing yet when clicked.
- `tools/saf.py` reads and writes `FFArchive.saf`, including the seeded MD5 hashes the game checks on start.
- `tools/patch_menu.py` backs up the archive on first run and can restore it with `--restore`.
