# Changelog

## 0.2.0
- Widescreen: the game draws 854 × 480 and fills a 16:9 screen. Stages of 800 × 600 are scaled up as a whole to the new width (1280-wide stages already fit), the menu shows the whole ocean behind it, menus and pop-ups are centred, and the HUD bar is widened with its own pattern.
- `tools/patch.py` replaces `tools/patch_menu.py`; it also patches `FeedingFrenzy.exe` (backed up to `FeedingFrenzy.exe.orig`).
- The Online label is built from letters cut out of the game's own bubbles; `tools/check_bubble.py` rebuilds Game Options the same way and matches the game's file pixel for pixel.

## 0.1.0
- Online bubble on the main menu, left of Game Options, with the hover glow. Its label is made of letters cut from the game's own bubbles, so it uses the same typeface. It does nothing yet when clicked.
- `tools/saf.py` reads and writes `FFArchive.saf`, including the seeded MD5 hashes the game checks on start.
- `tools/patch_menu.py` backs up the archive on first run and can restore it with `--restore`.
