<p align="center"><img src="crates/ffpatch/icon.png" width="128" alt="The patcher's icon: the Feeding Frenzy fish with a MOD badge"></p>

# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): true 16:9 widescreen, and online races for up to five players. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing else from the game is stored here, apart from the patcher's icon (the game's logo and fish with a MOD badge).

![Widescreen main menu with the new Online bubble](screenshots/menu.png)

![Widescreen gameplay](screenshots/gameplay.png)

![Your name and fish colour on the Online screen](screenshots/online-name.png)

![A room with five players, ready to race](screenshots/lobby.png)

![Racing: the other players' standings under the bar](screenshots/race.png)

![A new room carrying on from a saved race](screenshots/saved-race.png)

## Status

| Part | State |
|---|---|
| Widescreen 854 × 480 (16:9) | Done: the ocean fills the screen, menus and pop-ups centred, HUD bar widened |
| Online bubble on the main menu | Done, lettered in the game's own bubble typeface, with the hover glow |
| Online rooms (LAN, or over a VPN) | Done: create a room or pick one from the rooms list, up to 5 players, Ready, the host starts the race |
| Racing | Done: everyone's fish in your ocean, live standings, start stages together |
| Saved races | Done: a new room can carry on from the host's saved stage, everyone with their own score and lives |
| Name, fish colour and species | Done: picked on the Online screen with a preview; your fish is that colour and species in your game and everyone else's |
| One shared sea | Done: the host runs the fish and every sea shows them; eaten fish leave every sea; players eat each other |
| Chat, pause, handover | Done: chat with speech bubbles, the host's pause holds everyone, the room outlives its host |

## Install
1. Download `FeedingFrenzyPatches-vX.Y.Z.exe` from the latest [release](../../releases/latest).
2. Close the game and put the exe in the game folder, next to `FeedingFrenzy.exe`.
3. Run it.

That is all: the one exe carries `ffmod.dll` and cnc-ddraw inside it, and nothing else needs installing. Windows SmartScreen may warn about a downloaded program it does not know yet; choose **More info**, then **Run anyway**.

The first run backs up `FFArchive.saf` and `FeedingFrenzy.exe` to `.orig` copies. Every run rebuilds the patched files from those backups, so running it again after an update is safe.

The patcher also adds [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) (MIT; the copy in [`bin/cnc-ddraw`](bin/cnc-ddraw) is built into the patcher, which writes its license next to it as `ddraw-LICENSE.txt`): it gives the game a sharp, borderless fullscreen picture at your monitor's resolution instead of switching the monitor to 640 x 480, and with the widescreen patch the picture fills a 16:9 screen with no black bars. Its settings are in `ddraw.ini` next to the game. If the game folder already has a `ddraw.dll`, yours is kept, settings and all.

## Play online
Everyone installs the patch. On the Online screen (the **Online** bubble on the main menu), click the **Name** box to type the name the others see (Enter keeps it), click a colour for your fish (the first keeps it as the game draws it), and pick its species with the arrows beside the fish: the stage's own fish, or any of the game's seven player fish (Angel, Eddie, J.D., Leon, Orca, Spike and Max). Your fish swims there as the others will see it. Then:

1. One player clicks **Online** on the main menu, then **Create**. That opens their room. Windows may ask whether Feeding Frenzy may use the network: allow it (private networks are enough).
2. The others click **Online**, then **Connect**. The rooms list shows every room on your network with how many are in it (a room holds 5); a room of another patch version shows as "other version" and cannot be joined, so update to the same release. Click a room to join it.
3. In the room everyone sees who is in it, each with their fish. Players click **Ready** when they are set (**Cancel** takes it back); the host sees who is.
4. The host clicks **Go** under **New Game** or **Time Attack**, and everyone's game starts it.
5. On a stage's start screen, the first player to click **Continue** starts it for everyone waiting on that same stage's start screen. A line under Continue shows who is waiting there and who is still racing.
6. Late? Join the room anyway (the rooms list says when it is racing): you are sent to the stage the host is on, and Continue puts you in the race.

**Saved races.** Every player's game remembers where they got to in their last online race: the stage, and their score and lives as that stage began. Next time, in any room, the host's room shows a third choice, **Saved Race**, with the stage and score it would carry on from. The host clicks **Go** under it and everyone starts the host's saved stage, each with their own saved score and lives (a player with no saved race starts that stage fresh). The save is in `ffmod.ini`, section `[race]`.

Everyone shares one sea: the host's game runs the fish, and every player's sea shows the same fish in the same places; a fish someone eats is gone for everyone, and the fish chase and flee every player, not only the host. A fish at least 20% bigger than another player's can eat that player: they lose a life (unless they are still invincible after starting or respawning) and the eater gets 100 points. When the host pauses, everyone is paused until the host resumes. To talk, press **T** (in the room or racing), type, and press **Enter**: the message shows at the bottom left for everyone, and in a speech bubble over your fish. **Esc** drops it. While you race, your fish is your colour and species, with that species' mouth and size to be hit at (the stage's speed stays, so the race is fair), and the other players' fish swim in your ocean as see-through ghosts in their colours and species, with their names over them, and the standings (everyone's score, best first) are on the right under the bar. You each eat, grow and finish stages on your own; when someone is on a different stage, the standings say which. **Back** in the room leaves it. If the host leaves (or their game or PC goes), the player who joined first takes over as host and everyone else follows them, race and all. Clicking **Online** while you are in a room takes you back to it, and the host can start the next race from there.

Not on the same network? Use a VPN that puts you on one network (Radmin VPN, ZeroTier and the like); the rooms list finds rooms over it too. If a room still does not show up, put the host's address in `ffmod.ini` next to `FeedingFrenzy.exe` and the rooms list asks that address too:

```ini
[online]
name=Fishy          ; the name the others see (default: your Windows user name; set on the Online screen)
color=6             ; your fish colour, 0-8 (set on the Online screen)
species=3           ; your fish, 0 the stage's own, 1-7 Angel, Eddie, J.D., Leon, Orca, Spike, Max
host=192.168.1.20   ; also look for a room at this address
```

The game uses UDP port 47321 (to find rooms) and TCP port 47322 (in a room).

Trying it on two PCs for the first time? [docs/two-pc-test.md](docs/two-pc-test.md) is a 15-minute checklist, and says what to send when something does not work.

## Tests
`fftest` (built with the rest, in `target\i686-pc-windows-msvc\release`) plays the patched game on this PC with windowed copies in `%TEMP%`, and saves screenshots next to them. Run `fftest <test>`:

- `online` plays a full room: six copies, one creating a room and four joining it from the rooms list. It checks that they all join and get ready, that a sixth player is told the room is full, that everyone's race and stage start with the host's, that each game draws the other four fish, each in its player's colour and species (and its own too), and shows all five scores, that everyone notices when a player leaves, and that when the host goes the first to have joined takes over and the race goes on.
- `name` types a new name on the Online screen and picks a colour, and checks that both are kept, that the screen shows your fish in that colour, that the typing sets off nothing else in the game, and that a restarted game reads them back.
- `resume` gives two copies a saved race (different stages, scores and lives), opens a room and starts the Saved Race, and checks that both start the host's stage, each with their own score and lives, start the stage together, and save it again.
- `screens` starts one stage of every backdrop (and Time Attack), checks that each fills the wide screen, and saves screenshots of the start, playing and pause screens.
- `bubble` rebuilds the Game Options bubble from its cut letters and compares it with the game's file.
- `species` plays a stage with each of the seven species as your fish.
- `sea` races two games and checks their seas have the same fish, and that a fish one player eats leaves the other's sea.
- `bite` has a bigger fish swim onto another player's and checks the other player loses a life and the eater gets the points.
- `chase` leaves the other player still and checks the host's fish flee them (as the game's rules say shrimp flee players).
- `chat` has a player type a message mid-race and checks it shows in both games, and that one dropped with Esc goes nowhere.
- `pause` checks the host's pause pauses the other player, that their Resume waits for the host, and the host's resume resumes them.
- `latejoin` has a player join a room mid-race and checks they are sent to the host's stage and join the shared sea.
- `blip` drops a player's connection while the host stays and checks they rejoin the same room (no takeover).
- `version` checks a room of another version shows as "other version" and is not joined.
- `install` patches and restores a scratch copy of the game folder, and checks that cnc-ddraw is added when the game has none, a player's own is kept, and `--restore` puts everything back.
- `all` runs them all.

`cargo test` checks the archive reader and writer.

## Build
Install [Rust](https://rustup.rs) (1.100 or newer); everything is 32-bit, like the game, so also run `rustup target add i686-pc-windows-msvc`. Then, in the repo:

```
cargo build --release
```

builds `ffpatch.exe`, `ffmod.dll` and `fftest.exe` in `target\i686-pc-windows-msvc\release` (a development `ffpatch.exe` installs the `ffmod.dll` next to it). A release build carries `ffmod.dll` inside it: build `ffmod` first, then `ffpatch` with `FFPATCH_EMBED_DLL` set to the built `ffmod.dll`, as [the release workflow](.github/workflows/release.yml) does.

## Releases
Releases are built by GitHub Actions. To make one: set the version in `Cargo.toml`, add a `## X.Y.Z` section to `CHANGELOG.md`, commit, then push a tag:

```
git tag vX.Y.Z
git push origin vX.Y.Z
```

The workflow checks that the tag, `Cargo.toml` and `CHANGELOG.md` agree, runs the format, lint and unit test checks, builds the patcher with `ffmod.dll` inside, and publishes the release with the exe, a zip (the exe, a README and the licenses), their SHA-256 sums, and the changelog section as notes. Every push also runs the same checks ([CI](.github/workflows/ci.yml)).

## Uninstall
Close the game and run `FeedingFrenzyPatches-vX.Y.Z.exe --restore` from a command prompt in the game folder, or copy the `.orig` files back over `FFArchive.saf` and `FeedingFrenzy.exe`.

## How it works
The game keeps its menus, art and settings in `FFArchive.saf`, and refuses to start if a file in it has been changed. Each file, and the archive's table of contents, carries an MD5 hash started from a state seeded with `FFAS` instead of the standard one, so an edited archive needs new hashes. [`crates/saf`](crates/saf/src/lib.rs) reads and writes the archive with those hashes; the format is described at the top of that file.

Everything is Rust, in four crates: `saf` (the archive), `ffpatch` (the patcher), `ffmod` (the DLL) and `fftest` (the tests).

- [`crates/ffpatch/src/bubble.rs`](crates/ffpatch/src/bubble.rs) draws the Online bubble. The bubble labels use a typeface that ships nowhere else, so the label is built from letters cut out of the Game Options and High Scores bubbles (the n is the h of "High" with its tall stem cut down), set on the Game Options bubble with its label painted out. Every other pixel is the game's own.
- `fftest bubble` proves the method: it takes the Game Options bubble apart the same way, puts "Game Options" back together from the cut letters, and compares it with the game's file (it matches pixel for pixel).
- [`widescreen.rs`](crates/ffpatch/src/widescreen.rs) makes the game draw 854 × 480. Five places in the exe still assumed a 640-wide screen: the screen size itself, the mouse's play area (leaving it paused the game), the screen's middle (camera, stage messages, which way new fish swim), the player fish's camera size (it also sized the backgrounds' parallax), and the HUD meters' positions. In the archive, worlds of 800 × 600 are scaled up as a whole to 854 wide, nothing stretched out of shape; the menu shows the whole SunkenTreasure ocean its old background was cut from; screens built for 640 are moved to the middle; and the HUD bar is widened with its own repeating pattern, rebuilt from the bar itself.
- [`online.rs`](crates/ffpatch/src/online.rs) adds the online pop-ups (Online with the name box and fish colours, the rooms list, the room for the host and for the players) to the archive, in the style of Game Options and with the game's own buttons, and a few bytes to the exe that load `ffmod.dll` before the game starts. The game's button font only has the letters its own buttons use, so the new buttons say Create, Connect, Ok, Go and Back.
- [`crates/ffmod`](crates/ffmod/src/lib.rs) is `ffmod.dll`. It replaces four of the game's virtual functions: the menu's action handler, which gains the online actions and starts everyone's race together; the stage screens' action handler, so Continue starts everyone waiting on that stage; the player fish's art loader, which hands the game's own colour filter our tint in an online room; and the display's present, which runs the room and draws the rooms list, the players, the other fish and the standings over each frame, in the game's own fonts and with the game's own fish art. Rooms answer a UDP question sent to every network the PC is on, and in a room each player keeps one TCP connection to the host, who passes on everyone's position and score.
- [`ffpatch`](crates/ffpatch/src/lib.rs) adds the Online bubble to `config/mainmenu.xml`, applies widescreen and online play, and writes the patched archive and exe.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
