//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::{take, thread};
use crate::Post;
use windows::core::*;
use windows::Win32::Foundation::{RECT, WAIT_OBJECT_0};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER};

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The screen at a point of the desktop, by the name this interface has for it.
fn monitor(d: &IDesktopWallpaper, x: i32, y: i32) -> Option<HSTRING> {
    unsafe {
        let all: Vec<HSTRING> = (0..d.GetMonitorDevicePathCount().ok()?).filter_map(|i| Some(HSTRING::from(take(d.GetMonitorDevicePathAt(i).ok()?)))).collect();
        let rects: Vec<RECT> = all.iter().map(|m| d.GetMonitorRECT(m).unwrap_or_default()).collect();
        rects.iter().position(|r| holds(r, x, y)).map(|i| all[i].clone())
    }
}
fn holds(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = monitor(&d, x, y).and_then(|m| d.GetWallpaper(&m).ok()).map(take).unwrap_or_default();
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load(f, w.max(h) * 2) {
            Ok(i) => crop(&i, w, h),
            Err(_) => plain(20, 22, 30),
        },
    }
}
fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

/// Reports possible wallpaper changes. Slideshow changes are not broadcast reliably, but Windows writes
/// them to this registry key.
pub fn watch(post: Post<()>) {
    thread("desktop", move || unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Control Panel\Desktop"), None, KEY_NOTIFY, &mut k).is_err() {
            return;
        }
        let Ok(e) = CreateEventW(None, false, false, None) else { return };
        let arm = || RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_LAST_SET, Some(e), true).is_ok();
        if !arm() {
            return;
        }
        while WaitForSingleObject(e, INFINITE) == WAIT_OBJECT_0 {
            // One change is written in several steps, so wait for it to settle.
            loop {
                if !arm() {
                    return;
                }
                if WaitForSingleObject(e, 500) != WAIT_OBJECT_0 {
                    break;
                }
            }
            post(());
        }
    });
}

/// Change the picture of the screen at that point. Windows 10 sometimes takes the call and keeps
/// the old picture, above all when the file has the same name as before, so this tries the screen,
/// then every screen, then the old way every program used, and checks what Windows says after.
pub fn set(path: &str, x: i32, y: i32) -> bool {
    if !std::path::Path::new(path).is_file() {
        return false;
    }
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let shows = |d: &IDesktopWallpaper| {
        let one = monitor(d, x, y).and_then(|m| unsafe { d.GetWallpaper(&m) }.ok()).map(take).unwrap_or_default();
        let all = unsafe { d.GetWallpaper(PCWSTR::null()) }.map(take).unwrap_or_default();
        one.ends_with(&name) || all.ends_with(&name)
    };
    if let Ok(d) = desktop() {
        unsafe {
            let _ = d.SetPosition(DWPOS_FILL);
            if let Some(m) = monitor(&d, x, y) {
                let _ = d.SetWallpaper(&m, &HSTRING::from(path));
            }
            if shows(&d) {
                remember(path);
                return true;
            }
            let _ = d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path));
            if shows(&d) {
                remember(path);
                return true;
            }
        }
    }
    // The old way: one picture for every screen, written down and told to everyone at once.
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let done = unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(wide.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
    let ok = done.is_ok() && desktop().is_ok_and(|d| shows(&d));
    if ok {
        remember(path);
    }
    ok
}

/// Wallpapers actually used before, newest first: the one on the desktop now, then the
/// history CORE Bar keeps of wallpapers that were really set (by CORE Bar, or seen on the
/// desktop after a change in Windows). Nothing is imported from Pictures, Downloads or the
/// folders Windows came with: a picture the user never used as a wallpaper never shows here.
pub fn choices(max: usize) -> Vec<String> {
    let current = match current(0, 0) {
        Picture::File(f) if !f.to_lowercase().ends_with("transcodedwallpaper") => Some(f),
        _ => None,
    };
    if let Some(f) = &current {
        remember(f);
    }
    let mut out: Vec<String> = vec![];
    let mut push = |p: String| {
        if std::path::Path::new(&p).is_file() && !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    };
    if let Some(f) = current {
        push(f);
    }
    for p in history() {
        push(p);
    }
    // Wallpapers CORE Bar set before the history file existed live in its designs folder.
    let picture = |p: &std::path::Path| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str()));
    let mut mine: Vec<_> = std::fs::read_dir(crate::util::data_dir().join("designs")).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| picture(p)).collect();
    mine.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    for p in mine {
        push(p.to_string_lossy().into_owned());
    }
    out.truncate(max);
    out
}

fn history_file() -> std::path::PathBuf {
    crate::util::data_dir().join("wallpaper-history.txt")
}
fn history() -> Vec<String> {
    std::fs::read_to_string(history_file()).map(|t| t.lines().map(str::to_string).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}
/// Put a wallpaper that was really set at the front of the history, once, newest first.
/// Changing wallpaper three or four times leaves all of them here to switch back to.
pub fn remember(path: &str) {
    if path.is_empty() || path.to_lowercase().ends_with("transcodedwallpaper") || !std::path::Path::new(path).is_file() {
        return;
    }
    let kept = history_order(path, &history());
    let file = history_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, kept.join("\n"));
}
/// The history with `path` first and no repeats, keeping the newest two dozen.
fn history_order(path: &str, old: &[String]) -> Vec<String> {
    let mut out = vec![path.to_string()];
    for p in old {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            out.push(p.clone());
        }
    }
    out.truncate(24);
    out
}

/// Set the lock screen picture. Windows may refuse for a program that is not installed as an
/// app; then this answers false and the caller opens the Windows lock screen settings instead.
pub fn lock_screen(path: &str) -> bool {
    use windows::Storage::StorageFile;
    use windows::System::UserProfile::LockScreen;
    let set = || -> Result<()> {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        LockScreen::SetImageFileAsync(&file)?.join()
    };
    set().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_every_wallpaper_used_once_newest_first() {
        let old = vec![r"C:\a.jpg".to_string(), r"C:\b.jpg".to_string(), r"C:\c.jpg".to_string()];
        assert_eq!(history_order(r"C:\d.jpg", &old), vec![r"C:\d.jpg", r"C:\a.jpg", r"C:\b.jpg", r"C:\c.jpg"]);
        // Switching back moves it to the front instead of repeating it.
        assert_eq!(history_order(r"c:\B.JPG", &old), vec![r"c:\B.JPG", r"C:\a.jpg", r"C:\c.jpg"]);
    }

    #[test]
    fn a_point_belongs_to_one_screen() {
        // A main screen above two others, as Windows numbers the desktop.
        let screens = [(0, 0, 2560, 1440), (-640, 1440, 1280, 2520), (1280, 1440, 3200, 2520)].map(|(left, top, right, bottom)| RECT { left, top, right, bottom });
        let at = |x, y| screens.iter().enumerate().filter(|(_, r)| holds(r, x, y)).map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!([at(1280, 720), at(320, 1980), at(2240, 1980)], [[0], [1], [2]]);
        assert_eq!((at(1279, 1440), at(1280, 1440)), (vec![1], vec![2]), "the edge between two screens");
        assert!(at(-700, 0).is_empty());
    }
}
