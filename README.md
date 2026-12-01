# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): true 16:9 widescreen and online play with a friend. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing from the game is stored here.

![Widescreen main menu with the new Online bubble](screenshots/menu.png)

![Widescreen gameplay](screenshots/gameplay.png)

![Online: each player sees the other's fish and score](screenshots/online.png)

## Status

| Part | State |
|---|---|
| Widescreen 854 × 480 (16:9) | Done: the ocean fills the screen, menus and pop-ups centred, HUD bar widened |
| Online bubble on the main menu | Done, lettered in the game's own bubble typeface, with the hover glow |
| Online play (LAN, or over a VPN) | Done: Online screen, host or join, start together, see the other player's fish and score |
| A second player fish sharing one ocean | Not possible without rewriting the game: it is built around one player (see [docs/reverse-engineering.md](docs/reverse-engineering.md)) |

## Install
1. Install Python 3.11 or newer, then run `pip install -r requirements.txt`.
2. Clone this repo into the game folder as `Patches` (next to `FeedingFrenzy.exe`).
3. Close the game and run `python Patches/tools/patch.py`.

The first run backs up `FFArchive.saf` and `FeedingFrenzy.exe` to `.orig` copies. Every run rebuilds the patched files from those backups, so running it again after an update is safe.

Use [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) for a sharp, borderless fullscreen picture (otherwise the game switches your monitor to a low resolution): put its `ddraw.dll` and `ddraw.ini` next to `FeedingFrenzy.exe` and set `fullscreen=true`, `windowed=true` and `maintas=true` in the ini. With the widescreen patch the picture fills a 16:9 screen with no black bars.

## Play online
Both players install the patch. Then:

1. One player clicks **Online** on the main menu, then **Create**. Windows may ask whether Feeding Frenzy may use the network: allow it (private networks are enough).
2. The other player clicks **Online**, then **Connect**. The game finds the host on your network by itself; both screens then say who you are playing with.
3. Click **Back**. The host starts **New Game** or **Time Attack**, and the guest's game starts the same one.
4. On a stage's start screen, the first player to click **Continue** starts it for both (if the other player is on the same stage's start screen too).

While you play, the other player's fish swims in your ocean as a see-through ghost with their name over it, and their score is on the right under the bar. It is a race: you each eat, grow and finish stages on your own; when you are on different stages, the score line says which stage the other player is on.

Not on the same network? Use a VPN that puts you on one network (Radmin VPN, ZeroTier and the like); the game finds the host over it too. To connect to an address directly, put it in `ffmod.ini` next to `FeedingFrenzy.exe`:

```ini
[online]
name=Fishy          ; the name the other player sees (default: your Windows user name)
host=192.168.1.20   ; the host's address; leave it out to find the host by itself
```

The game uses UDP port 47321 (to find each other) and TCP port 47322.

## Tests
- `python Patches/tools/test_online.py` plays both sides of an online game on this PC: it starts two windowed copies of the patched game (in `%TEMP%fmod-test`), one hosting and one joining, and checks that they find each other, connect, start the stage together, see each other's fish and score, and notice when one leaves.
- `python Patches/tools/test_screens.py` starts one stage of every backdrop (and Time Attack), checks that each fills the wide screen, and saves screenshots of the start, playing and pause screens (in `%TEMP%fmod-screens`).
- `python Patches/tools/check_bubble.py` rebuilds the Game Options bubble from its cut letters and compares it with the game's file.

## Uninstall
Close the game and run `python Patches/tools/patch.py --restore`, or copy the `.orig` files back over `FFArchive.saf` and `FeedingFrenzy.exe`.

## How it works
The game keeps its menus, art and settings in `FFArchive.saf`, and refuses to start if a file in it has been changed. Each file, and the archive's table of contents, carries an MD5 hash started from a state seeded with `FFAS` instead of the standard one, so an edited archive needs new hashes. [`tools/saf.py`](tools/saf.py) reads and writes the archive with those hashes; the format is described at the top of that file.

- [`tools/bubble.py`](tools/bubble.py) draws the Online bubble. The bubble labels use a typeface that ships nowhere else, so the label is built from letters cut out of the Game Options and High Scores bubbles (the n is the h of "High" with its tall stem cut down), set on the Game Options bubble with its label painted out. Every other pixel is the game's own.
- [`tools/check_bubble.py`](tools/check_bubble.py) proves the method: it takes the Game Options bubble apart the same way, puts "Game Options" back together from the cut letters, and compares it with the game's file (it matches pixel for pixel).
- [`tools/widescreen.py`](tools/widescreen.py) makes the game draw 854 × 480. Five places in the exe still assumed a 640-wide screen: the screen size itself, the mouse's play area (leaving it paused the game), the screen's middle (camera, stage messages, which way new fish swim), the player fish's camera size (it also sized the backgrounds' parallax), and the HUD meters' positions. In the archive, worlds of 800 × 600 are scaled up as a whole to 854 wide, nothing stretched out of shape; the menu shows the whole SunkenTreasure ocean its old background was cut from; screens built for 640 are moved to the middle; and the HUD bar is widened with its own repeating pattern, rebuilt from the bar itself.
- [`tools/online.py`](tools/online.py) adds the Online screen to the archive and a few bytes to the exe that load `ffmod.dll` before the game starts.
- [`mod/`](mod/) is `ffmod.dll` (C++, built with `moduild.bat`; a built copy is in [`bin/`](bin/)). It replaces two of the game's virtual functions: the menu's action handler, which gains the Online actions and starts both games together, and the display's present, which runs the network session and draws the other player's fish and score over each frame in the game's own fonts and with the game's own fish art. Networking is plain Winsock: a UDP broadcast to find the host and one TCP connection.
- [`tools/patch.py`](tools/patch.py) adds the Online bubble to `config/mainmenu.xml`, applies widescreen and online play, and writes the patched archive and exe.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
