//! Running windowed copies of the patched game and watching them: their logs, their
//! windows, screenshots.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const COPY: [&str; 7] =
    ["FeedingFrenzy.exe", "FFArchive.saf", "GDF.dll", "ffmod.dll", "ddraw.dll", "resources", "Shaders"];

const DDRAW_INI: &str = "[ddraw]
width=854
height=480
fullscreen=false
windowed=true
maintas=true
border=true
renderer=auto
nonexclusive=false
adjmouse=true
devmode=true
posX={x}
posY={y}
savesettings=0
";

pub fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        if e.file_type()?.is_dir() { copy_dir(&e.path(), &to)? } else { std::fs::copy(e.path(), to).map(|_| ())? }
    }
    Ok(())
}

/// A windowed copy of the game at `dst`, its window at (x, y), with no log and no
/// ffmod.ini (so no name, colour or saved race) from an earlier test.
pub fn make_copy(src: &Path, dst: &Path, x: i32, y: i32) {
    std::fs::create_dir_all(dst).unwrap();
    for name in COPY {
        let (s, d) = (src.join(name), dst.join(name));
        if !s.exists() {
            continue;
        }
        if s.is_dir() {
            if !d.exists() {
                copy_dir(&s, &d).unwrap();
            }
        } else {
            std::fs::copy(&s, &d).unwrap();
        }
    }
    std::fs::write(dst.join("ddraw.ini"), DDRAW_INI.replace("{x}", &x.to_string()).replace("{y}", &y.to_string()))
        .unwrap();
    for name in ["ffmod.log", "ffmod.ini"] {
        let _ = std::fs::remove_file(dst.join(name));
    }
}

/// How a copy is started: FFMOD_AUTO and friends (see crates/ffmod lib.rs).
pub struct Start<'a> {
    pub role: &'a str,
    pub name: &'a str,
    pub players: usize,
    pub how: &'a str,
    pub color: Option<i32>,
    pub env: Vec<(&'a str, String)>,
}

impl<'a> Start<'a> {
    pub fn new(role: &'a str, name: &'a str) -> Start<'a> {
        Start { role, name, players: 2, how: "onlineGoNew", color: None, env: Vec::new() }
    }
}

pub fn start(folder: &Path, s: Start) -> Child {
    let mut c = Command::new(folder.join("FeedingFrenzy.exe"));
    c.current_dir(folder)
        .env("FFMOD_AUTO", s.role)
        .env("FFMOD_NAME", s.name)
        .env("FFMOD_PLAYERS", s.players.to_string())
        .env("FFMOD_START", s.how)
        .env_remove("FFMOD_COLOR");
    if let Some(col) = s.color {
        c.env("FFMOD_COLOR", col.to_string());
    }
    if s.role == "join" {
        c.env("FFMOD_HOST", ""); // find the host on the network, as a player would
    }
    for (k, v) in s.env {
        c.env(k, v);
    }
    c.spawn().expect("start FeedingFrenzy.exe")
}

pub fn read_log(folder: &Path) -> String {
    std::fs::read(folder.join("ffmod.log")).map(|b| saf::latin1(&b)).unwrap_or_default()
}

pub fn wait_for(mut cond: impl FnMut() -> bool, secs: f64) -> bool {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

pub fn sleep(secs: f64) {
    std::thread::sleep(Duration::from_secs_f64(secs));
}

pub fn window_of(pid: u32) -> HWND {
    struct Find {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn cb(w: HWND, p: LPARAM) -> BOOL {
        // SAFETY: p is our Find.
        unsafe {
            let f = &mut *(p as *mut Find);
            let mut pid = 0;
            GetWindowThreadProcessId(w, &mut pid);
            if pid == f.pid && IsWindowVisible(w) != 0 {
                f.found = w;
                return 0;
            }
        }
        1
    }
    let mut f = Find { pid, found: std::ptr::null_mut() };
    // SAFETY: plain Win32 call.
    unsafe { EnumWindows(Some(cb), &mut f as *mut _ as LPARAM) };
    f.found
}

/// A picture of the game's window (its client area), saved as a PNG.
pub fn screenshot(pid: u32, path: &Path) -> bool {
    let hwnd = window_of(pid);
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: plain GDI calls on our own bitmap.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right, r.bottom);
        if w <= 0 || h <= 0 {
            return false;
        }
        let hdc = GetDC(hwnd);
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        SelectObject(mem, bmp);
        PrintWindow(hwnd, mem, 3);
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        GetDIBits(mem, bmp, 0, h as u32, buf.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(hwnd, hdc);
        let mut im = image::RgbImage::new(w as u32, h as u32);
        for (i, p) in im.pixels_mut().enumerate() {
            *p = image::Rgb([buf[i * 4 + 2], buf[i * 4 + 1], buf[i * 4]]);
        }
        im.save(path).is_ok()
    }
}

/// Close games still running from an earlier test (only those started from base).
pub fn close_leftovers(base: &Path) {
    let _ = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Get-Process FeedingFrenzy -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{}*' }} | Stop-Process -Force",
                base.display()
            ),
        ])
        .status();
    sleep(1.0);
}

/// Ask a game to close (as its window's close button does).
pub fn close_window(pid: u32) {
    // SAFETY: plain Win32 call.
    unsafe { PostMessageW(window_of(pid), WM_CLOSE, 0, 0) };
}

/// Wait up to `secs` for a game to end; its exit code.
pub fn wait_exit(c: &mut Child, secs: f64) -> Option<i32> {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        if let Ok(Some(s)) = c.try_wait() {
            return s.code();
        }
        sleep(0.2);
    }
    None
}

pub fn kill(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}

/// Sweep the mouse over a game's window for `secs`, so its fish swims around.
pub fn swim_mouse(pid: u32, secs: f64) {
    let hwnd = window_of(pid);
    // SAFETY: plain Win32 calls.
    unsafe {
        // Windows may refuse to switch focus while someone uses the PC: keep asking.
        let t0 = Instant::now();
        while GetForegroundWindow() != hwnd && t0.elapsed().as_secs_f64() < 5.0 {
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            sleep(0.2);
        }
        if GetForegroundWindow() != hwnd {
            println!("(Windows did not give the host's window the focus; its fish may not follow the mouse)");
        }
        let mut pt = POINT { x: 0, y: 0 };
        windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt);
        let t0 = Instant::now();
        while t0.elapsed().as_secs_f64() < secs {
            let s = t0.elapsed().as_secs_f64();
            SetCursorPos(pt.x + 427 + (300.0 * (s * 1.3).sin()) as i32, pt.y + 280 + (120.0 * (s * 2.1).sin()) as i32);
            sleep(0.05);
        }
    }
}

/// The checks of one test, printed as they are made.
#[derive(Default)]
pub struct Checks {
    results: Vec<(String, bool)>,
}

impl Checks {
    pub fn check(&mut self, name: &str, ok: bool) -> bool {
        println!("{} {name}", if ok { "PASS" } else { "FAIL" });
        self.results.push((name.to_string(), ok));
        ok
    }

    pub fn failed(&self) -> bool {
        self.results.iter().any(|(_, ok)| !ok)
    }
}
