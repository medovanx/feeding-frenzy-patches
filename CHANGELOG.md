# Changelog

## 0.1.0
- Online bubble on the main menu, left of Game Options, with the hover glow. Its label is made of letters cut from the game's own bubbles, so it uses the same typeface. It does nothing yet when clicked.
- `tools/saf.py` reads and writes `FFArchive.saf`, including the seeded MD5 hashes the game checks on start.
- `tools/patch_menu.py` backs up the archive on first run and can restore it with `--restore`.
