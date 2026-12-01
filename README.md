# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): true 16:9 widescreen, online play (starting with LAN) and more to come. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing from the game is stored here.

![Widescreen main menu with the new Online bubble](screenshots/menu.png)

![Widescreen gameplay](screenshots/gameplay.png)

## Status

| Part | State |
|---|---|
| Widescreen 854 × 480 (16:9) | Done: the ocean fills the screen, menus and pop-ups centred, HUD bar widened |
| Online bubble on the main menu | Done, lettered in the game's own bubble typeface, with the hover glow |
| Online screen (Host / Join) | Next |
| Second player fish on one PC | Planned |
| LAN play (host runs the game, the other PC joins) | Planned |

## Install
1. Install Python 3.11 or newer, then run `pip install -r requirements.txt`.
2. Clone this repo into the game folder as `Patches` (next to `FeedingFrenzy.exe`).
3. Close the game and run `python Patches/tools/patch.py`.

The first run backs up `FFArchive.saf` and `FeedingFrenzy.exe` to `.orig` copies. Every run rebuilds the patched files from those backups, so running it again after an update is safe.

Use [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) for a sharp, borderless fullscreen picture (otherwise the game switches your monitor to a low resolution): put its `ddraw.dll` and `ddraw.ini` next to `FeedingFrenzy.exe` and set `fullscreen=true`, `windowed=true` and `maintas=true` in the ini. With the widescreen patch the picture fills a 16:9 screen with no black bars.

## Uninstall
Close the game and run `python Patches/tools/patch.py --restore`, or copy the `.orig` files back over `FFArchive.saf` and `FeedingFrenzy.exe`.

## How it works
The game keeps its menus, art and settings in `FFArchive.saf`, and refuses to start if a file in it has been changed. Each file, and the archive's table of contents, carries an MD5 hash started from a state seeded with `FFAS` instead of the standard one, so an edited archive needs new hashes. [`tools/saf.py`](tools/saf.py) reads and writes the archive with those hashes; the format is described at the top of that file.

- [`tools/bubble.py`](tools/bubble.py) draws the Online bubble. The bubble labels use a typeface that ships nowhere else, so the label is built from letters cut out of the Game Options and High Scores bubbles (the n is the h of "High" with its tall stem cut down), set on the Game Options bubble with its label painted out. Every other pixel is the game's own.
- [`tools/check_bubble.py`](tools/check_bubble.py) proves the method: it takes the Game Options bubble apart the same way, puts "Game Options" back together from the cut letters, and compares it with the game's file (it matches pixel for pixel).
- [`tools/widescreen.py`](tools/widescreen.py) makes the game draw 854 × 480. Five places in the exe still assumed a 640-wide screen: the screen size itself, the mouse's play area (leaving it paused the game), the screen's middle (camera, stage messages, which way new fish swim), the player fish's camera size (it also sized the backgrounds' parallax), and the HUD meters' positions. In the archive, worlds of 800 × 600 are scaled up as a whole to 854 wide, nothing stretched out of shape; the menu shows the whole SunkenTreasure ocean its old background was cut from; screens built for 640 are moved to the middle; and the HUD bar is widened with its own repeating pattern, rebuilt from the bar itself.
- [`tools/patch.py`](tools/patch.py) adds the Online bubble to `config/mainmenu.xml`, applies widescreen, and writes the patched archive and exe.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
