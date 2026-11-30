# Feeding Frenzy LAN

Online play for Feeding Frenzy (2005), starting with LAN. This repo holds only the patch tools and code: every image and menu change is built from your own copy of the game when you install, and nothing from the game is stored here.

![Main menu with the new Online bubble](screenshots/menu.png)

## Status

| Part | State |
|---|---|
| Online bubble on the main menu | Done, in the game's own bubble style with the hover glow |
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

- [`tools/bubble.py`](tools/bubble.py) draws a menu bubble: it lifts an empty bubble from the New Game button, sets the label in the game's menu font with the original colours, and adds the glint and the hover glow.
- [`tools/patch_menu.py`](tools/patch_menu.py) adds the Online bubble to `config/mainmenu.xml` and writes the patched archive.

See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## AI disclosure
This mod was made with the help of an AI coding assistant (Claude, by Anthropic): code and documentation.
