//! ffmod.log next to the game: one line per event, with the time, flushed at once (the
//! tests read it while the game runs).

use std::fs::File;
use std::io::Write;
use std::sync::Mutex;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

static LOG: Mutex<Option<File>> = Mutex::new(None);

pub fn open(path: &std::path::Path) {
    *LOG.lock().unwrap() = File::create(path).ok();
}

pub fn line(s: &str) {
    let Ok(mut g) = LOG.lock() else { return };
    let Some(f) = g.as_mut() else { return };
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let _ = writeln!(f, "{:02}:{:02}:{:02}.{:03} {s}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    let _ = f.flush();
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::line(&format!($($t)*)) };
}
