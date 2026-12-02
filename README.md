<p align="center"><img src="crates/ffpatch/icon.png" width="128" alt="The patcher's icon: the Feeding Frenzy fish with a MOD badge"></p>

# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): true 16:9 widescreen, and online races for up to five players in one shared sea. One exe patches your own copy of the game: every image and menu change is built from your game files when you install. Apart from the patcher's icon, nothing from the game is stored here.

![Widescreen main menu with the new Online bubble](screenshots/menu.png)

## Features

| Feature | What it does |
|---|---|
| Widescreen | The game drawn at 854 × 480 (16:9): the ocean fills the screen, menus centred, HUD bar widened |
| Sharp fullscreen | [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) scales the game to your monitor instead of switching it to 640 × 480; windowed works too |
| Online rooms | Create a room or pick one from the rooms list, on your network or over a VPN; up to 5 players |
| Your fish | Pick your name, your fish's colour and its species (any of the game's seven player fish), before joining or with **Edit** in the room |
| One shared sea | Everyone swims in the host's sea: the same fish in the same places, and a fish someone eats is gone for everyone |
| Eat each other | A fish at least 20% bigger than another player's can eat them |
| Racing | Live standings for everyone; stages start together |
| Chat | Press **T** to talk; messages show in a speech bubble over your fish |
| Host pause | When the host pauses, everyone pauses |
| Saved races | A new room can carry on from the host's saved stage, everyone with their own score and lives |
| Join late | Join a room mid-race and go straight into the host's stage |
| Host handover | If the host leaves, the first player to have joined takes over and the race goes on |

## Screenshots

<table>
<tr><td align="center"><img src="screenshots/gameplay.png" width="260"><br>Widescreen</td><td align="center"><img src="screenshots/online.png" width="260"><br>Name, colour and species</td><td align="center"><img src="screenshots/rooms.png" width="260"><br>Rooms list</td></tr>
<tr><td align="center"><img src="screenshots/lobby.png" width="260"><br>The room</td><td align="center"><img src="screenshots/race.png" width="260"><br>Racing: standings, and Ben ate you</td><td align="center"><img src="screenshots/chat.png" width="260"><br>Chat</td></tr>
<tr><td align="center"><img src="screenshots/bite.png" width="260"><br>Eating another player</td><td align="center"><img src="screenshots/pause.png" width="260"><br>Host pause</td><td align="center"><img src="screenshots/waiting.png" width="260"><br>Waiting for the others</td></tr>
<tr><td align="center"><img src="screenshots/saved-race.png" width="260"><br>Saved race</td><td align="center"><img src="screenshots/ready.png" width="260"><br>Ready, waiting for the host</td><td align="center"><img src="screenshots/species.png" width="260"><br>Playing as Max</td></tr>
</table>

## Install
1. Download `FeedingFrenzyPatches-vX.Y.Z.exe` from the latest [release](../../releases/latest).
2. Close the game and put the exe in the game folder, next to `FeedingFrenzy.exe`.
3. Run it.

The exe carries everything it needs. Windows SmartScreen may warn about a program it does not know yet: choose **More info**, then **Run anyway**. The first run backs up `FFArchive.saf` and `FeedingFrenzy.exe` as `.orig` copies, and every run rebuilds the patched files from those, so running a newer release over an older one is safe. cnc-ddraw's settings are in `ddraw.ini` next to the game; a `ddraw.dll` you already had is kept.

## Play online
Everyone installs the same release (the Online screen shows its version at the bottom left). Click **Online** on the main menu, set your name, fish colour and species, then:

1. One player clicks **Create** to open a room. Windows may ask whether Feeding Frenzy may use the network: allow it.
2. The others click **Connect** and pick the room from the list.
3. Players click **Ready**; the host clicks **Go** under **New Game** or **Time Attack**. **Edit** in the room changes your name, colour or species without leaving it.
4. On a stage's start screen, **Continue** starts the stage for everyone waiting there.

Not on the same network? Use a VPN that puts you on one (Radmin VPN, ZeroTier and the like). If a room still does not show up, put the host's address in `ffmod.ini` next to `FeedingFrenzy.exe`:

```ini
[online]
host=192.168.1.20
```

The game uses UDP port 47321 (to find rooms) and TCP port 47322 (in a room).

## Uninstall
Close the game and run `FeedingFrenzyPatches-vX.Y.Z.exe --restore` from a command prompt in the game folder, or copy the `.orig` files back over `FFArchive.saf` and `FeedingFrenzy.exe`.

## Build
Install [Rust](https://rustup.rs) (1.100 or newer) and run `rustup target add i686-pc-windows-msvc` (the game is 32-bit). Then `cargo build --release` builds `ffpatch.exe` (the patcher), `ffmod.dll` (the online play) and `fftest.exe` (plays the patched game with windowed copies and checks it, `fftest all`) in `target\i686-pc-windows-msvc\release`. Releases are built by [GitHub Actions](.github/workflows/release.yml) from a version tag.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## Credits
[cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) by FunkyFr3sh (MIT), bundled in [`bin/cnc-ddraw`](bin/cnc-ddraw).

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
