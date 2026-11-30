# Feeding Frenzy Patches

Patches for Feeding Frenzy (2005): online play (starting with LAN) and more to come. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing from the game is stored here.

![Main menu with the new Online bubble](screenshots/menu.png)

## Status

| Part | State |
|---|---|
| Online bubble on the main menu | Done, lettered in the game's own bubble typeface, with the hover glow |
| Online screen (Host / Join) | Next |
| Second player fish on one PC | Planned |
| LAN play (host runs the game, the other PC joins) | Planned |

## Install
1. Install Python 3.11 or newer, then run `pip install -r requirements.txt`.
2. Clone this repo into the game folder as `Patches` (next to `FeedingFrenzy.exe`).
3. Close the game and run `python Patches/tools/patch_menu.py`.

The first run backs up `FFArchive.saf` to `FFArchive.saf.orig`. Every run rebuilds the patched archive from that backup, so running it again after an update is safe.

For a sharp, borderless fullscreen picture on modern screens (instead of the game switching your monitor to 640×480), put [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw)'s `ddraw.dll` and `ddraw.ini` next to `FeedingFrenzy.exe` and set `fullscreen=true`, `windowed=true` and `maintas=true` in the ini.

## Uninstall
Close the game and run `python Patches/tools/patch_menu.py --restore`, or copy `FFArchive.saf.orig` back over `FFArchive.saf`.

## How it works
The game keeps its menus, art and settings in `FFArchive.saf`, and refuses to start if a file in it has been changed. Each file, and the archive's table of contents, carries an MD5 hash started from a state seeded with `FFAS` instead of the standard one, so an edited archive needs new hashes. [`tools/saf.py`](tools/saf.py) reads and writes the archive with those hashes; the format is described at the top of that file.

- [`tools/bubble.py`](tools/bubble.py) draws the Online bubble. The bubble labels use a typeface that ships nowhere else, so the label is built from letters cut out of the Game Options and High Scores bubbles (the n is the h of "High" with its tall stem cut down), set on the Game Options bubble with its label painted out. Every other pixel is the game's own.
- [`tools/check_bubble.py`](tools/check_bubble.py) proves the method: it takes the Game Options bubble apart the same way, puts "Game Options" back together from the cut letters, and compares it with the game's file (it matches pixel for pixel).
- [`tools/patch_menu.py`](tools/patch_menu.py) adds the Online bubble to `config/mainmenu.xml` and writes the patched archive.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
