# cnc-ddraw

`ddraw.dll` here is [cnc-ddraw](https://github.com/FunkyFr3sh/cnc-ddraw) 7.1.0 by FunkyFr3sh, a DirectDraw replacement, unchanged, under the MIT license in `LICENSE`. It gives Feeding Frenzy a sharp, borderless fullscreen picture on modern Windows instead of switching the monitor to 640 x 480.

`ffpatch` puts it next to `FeedingFrenzy.exe`, with a `ddraw.ini` of its own (see `crates/ffpatch/src/ddraw.rs`), when the game folder has no `ddraw.dll` yet.
