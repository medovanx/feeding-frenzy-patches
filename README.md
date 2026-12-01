# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): true 16:9 widescreen, and online races for up to five players. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing from the game is stored here.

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
| Name and fish colour | Done: typed and picked on the Online screen; your fish is that colour in your game and everyone else's |
| Other players' fish sharing one ocean for real | Not possible without rewriting the game: it is built around one player (see [docs/reverse-engineering.md](docs/reverse-engineering.md)) |

## Install
1. Install Python 3.11 or newer, then run `pip install -r requirements.txt`.
2. Clone this repo into the game folder as `Patches` (next to `FeedingFrenzy.exe`).
3. Close the game and run `python Patches/tools/patch.py`.

The first run backs up `FFArchive.saf` and `FeedingFrenzy.exe` to `.orig` copies. Every run rebuilds the patched files from those backups, so running it again after an update is safe.

Use [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) for a sharp, borderless fullscreen picture (otherwise the game switches your monitor to a low resolution): put its `ddraw.dll` and `ddraw.ini` next to `FeedingFrenzy.exe` and set `fullscreen=true`, `windowed=true` and `maintas=true` in the ini. With the widescreen patch the picture fills a 16:9 screen with no black bars.

## Play online
Everyone installs the patch. On the Online screen (the **Online** bubble on the main menu), click the **Name** box to type the name the others see (Enter keeps it), and click a colour for your fish; the first colour keeps the fish as the game draws it. Then:

1. One player clicks **Online** on the main menu, then **Create**. That opens their room. Windows may ask whether Feeding Frenzy may use the network: allow it (private networks are enough).
2. The others click **Online**, then **Connect**. The rooms list shows every room on your network with how many are in it (a room holds 5). Click a room to join it.
3. In the room everyone sees who is in it. Players click **Ok** when they are ready; the host sees who is.
4. The host clicks **Go** under **New Game** or **Time Attack**, and everyone's game starts it.
5. On a stage's start screen, the first player to click **Continue** starts it for everyone waiting on that same stage's start screen.

**Saved races.** Every player's game remembers where they got to in their last online race: the stage, and their score and lives as that stage began. Next time, in any room, the host's room shows a third choice, **Saved Race**, with the stage and score it would carry on from. The host clicks **Go** under it and everyone starts the host's saved stage, each with their own saved score and lives (a player with no saved race starts that stage fresh). The save is in `ffmod.ini`, section `[race]`.

While you race, your fish is your colour and the other players' fish swim in your ocean as see-through ghosts in their colours, with their names over them, and the standings (everyone's score, best first) are on the right under the bar. You each eat, grow and finish stages on your own; when someone is on a different stage, the standings say which. **Back** in the room leaves it (for the host, it closes the room). Clicking **Online** while you are in a room takes you back to it, and the host can start the next race from there.

Not on the same network? Use a VPN that puts you on one network (Radmin VPN, ZeroTier and the like); the rooms list finds rooms over it too. If a room still does not show up, put the host's address in `ffmod.ini` next to `FeedingFrenzy.exe` and the rooms list asks that address too:

```ini
[online]
name=Fishy          ; the name the others see (default: your Windows user name; set on the Online screen)
color=6             ; your fish colour, 0-8 (set on the Online screen)
host=192.168.1.20   ; also look for a room at this address
```

The game uses UDP port 47321 (to find rooms) and TCP port 47322 (in a room).

## Tests
- `python Patches/tools/test_online.py` plays a full room on this PC: it starts six windowed copies of the patched game (in `%TEMP%\ffmod-test`), one creating a room and four joining it from the rooms list, and checks that they all join and get ready, that a sixth player is told the room is full, that everyone's race and stage start with the host's, that each game draws the other four fish, each in its player's colour (and tints its own), and shows all five scores, and that everyone notices when a player leaves and when the host closes the room.
- `python Patches/tools/test_name.py` types a new name on the Online screen and picks a colour, and checks that both are kept, that the typing sets off nothing else in the game, and that a restarted game reads them back.
- `python Patches/tools/test_resume.py` gives two copies a saved race (different stages, scores and lives), opens a room and starts the Saved Race, and checks that both start the host's stage, each with their own score and lives, start the stage together, and save it again.
- `python Patches/tools/test_screens.py` starts one stage of every backdrop (and Time Attack), checks that each fills the wide screen, and saves screenshots of the start, playing and pause screens (in `%TEMP%\ffmod-screens`).
- `python Patches/tools/check_bubble.py` rebuilds the Game Options bubble from its cut letters and compares it with the game's file.

## Uninstall
Close the game and run `python Patches/tools/patch.py --restore`, or copy the `.orig` files back over `FFArchive.saf` and `FeedingFrenzy.exe`.

## How it works
The game keeps its menus, art and settings in `FFArchive.saf`, and refuses to start if a file in it has been changed. Each file, and the archive's table of contents, carries an MD5 hash started from a state seeded with `FFAS` instead of the standard one, so an edited archive needs new hashes. [`tools/saf.py`](tools/saf.py) reads and writes the archive with those hashes; the format is described at the top of that file.

- [`tools/bubble.py`](tools/bubble.py) draws the Online bubble. The bubble labels use a typeface that ships nowhere else, so the label is built from letters cut out of the Game Options and High Scores bubbles (the n is the h of "High" with its tall stem cut down), set on the Game Options bubble with its label painted out. Every other pixel is the game's own.
- [`tools/check_bubble.py`](tools/check_bubble.py) proves the method: it takes the Game Options bubble apart the same way, puts "Game Options" back together from the cut letters, and compares it with the game's file (it matches pixel for pixel).
- [`tools/widescreen.py`](tools/widescreen.py) makes the game draw 854 × 480. Five places in the exe still assumed a 640-wide screen: the screen size itself, the mouse's play area (leaving it paused the game), the screen's middle (camera, stage messages, which way new fish swim), the player fish's camera size (it also sized the backgrounds' parallax), and the HUD meters' positions. In the archive, worlds of 800 × 600 are scaled up as a whole to 854 wide, nothing stretched out of shape; the menu shows the whole SunkenTreasure ocean its old background was cut from; screens built for 640 are moved to the middle; and the HUD bar is widened with its own repeating pattern, rebuilt from the bar itself.
- [`tools/online.py`](tools/online.py) adds the online pop-ups (Online, the rooms list, the room for the host and for the players) to the archive, in the style of Game Options and with the game's own buttons, and a few bytes to the exe that load `ffmod.dll` before the game starts. The game's button font only has the letters its own buttons use, so the new buttons say Create, Connect, Ok, Go and Back.
- [`mod/`](mod/) is `ffmod.dll` (C++, built with `mod\build.bat`; a built copy is in [`bin/`](bin/)). It replaces three of the game's virtual functions: the menu's action handler, which gains the online actions and starts everyone's race together; the stage screens' action handler, so Continue starts everyone waiting on that stage; and the display's present, which runs the room and draws the rooms list, the players, the other fish and the standings over each frame, in the game's own fonts and with the game's own fish art. Networking is plain Winsock: rooms answer a UDP question sent to every network the PC is on, and in a room each player keeps one TCP connection to the host, who passes on everyone's position and score.
- [`tools/patch.py`](tools/patch.py) adds the Online bubble to `config/mainmenu.xml`, applies widescreen and online play, and writes the patched archive and exe.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
