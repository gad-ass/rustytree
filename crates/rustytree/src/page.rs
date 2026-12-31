//! Optional disk-usage page for rustyfiles. The registration is the switch:
//! other windows saving their settings cannot accidentally turn it back on.
use std::io::{self, BufRead};
use std::path::PathBuf;
use gpui::App;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn registration() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let version = exe.parent()?;
    let addon = version.parent()?;
    if version.file_name()? != VERSION || addon.file_name()? != "rustytree" || !addon.join("installed.json").is_file() {
        return None;
    }
    Some(addon.parent()?.join("disk-usage-v1.json"))
}

fn read(file: &std::path::Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn selected(file: &std::path::Path) -> bool {
    read(file).is_some_and(|v| v["id"] == "rustytree" && v["version"] == VERSION)
}

/// Whether the switch is on; `None` where there is none to show. Reads files: not on the window's thread.
pub fn state() -> Option<bool> {
    let file = registration()?;
    if let Err(e) = follow_update(&file) {
        eprintln!("the disk usage tab stays with the version before: {e}");
    }
    Some(selected(&file))
}

/// rustyfiles only takes the exact version the file names, so after an update the choice was gone without a word. The new version
/// takes it over at its first start. It never makes a choice where there was none, and leaves another add-on's alone.
fn follow_update(file: &std::path::Path) -> io::Result<()> {
    let ours = read(file).is_some_and(|v| v["id"] == "rustytree" && v["version"].is_string() && v["version"] != VERSION);
    // (an old version whose window was still open during the update must not take it back)
    let installed = file.with_file_name("rustytree").join("installed.json");
    if ours && read(&installed).is_some_and(|v| v["version"] == VERSION) { change(file, true) } else { Ok(()) }
}

pub fn enable(on: bool) -> io::Result<()> {
    let file = registration().ok_or(io::ErrorKind::NotFound)?;
    change(&file, on)
}

fn change(file: &std::path::Path, on: bool) -> io::Result<()> {
    if on {
        let new = file.with_extension(format!("{}.new", std::process::id()));
        std::fs::write(&new, serde_json::to_vec(&serde_json::json!({"id":"rustytree", "version":VERSION}))?)?;
        std::fs::rename(new, file)?;
    } else if selected(file) {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

static OWNER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn embedded() -> bool {
    OWNER.get().is_some()
}

pub fn request(owner: String) {
    let _ = OWNER.set(owner);
}

// Only attach to the launching process. No window discovery, captions or screen coordinates.
fn attach(child: isize) -> bool {
    let Some(value) = OWNER.get() else { return false };
    let Some((pid, parent)) = value.split_once(' ') else { return false };
    let (Ok(pid), Ok(parent)) = (pid.parse::<u32>(), parent.parse::<isize>()) else { return false };
    let (child, parent) = (child as *mut _, parent as *mut _);
    unsafe {
        let mut owner = 0;
        if GetWindowThreadProcessId(parent, &mut owner) == 0 || owner != pid || !crate::win::started_by(pid) {
            return false;
        }
        let style = GetWindowLongW(child, GWL_STYLE) as u32;
        // The host paints above child windows (DirectComposition). Like its preview
        // handlers we use an owned, frameless surface with no taskbar entry.
        let style = (style & !WS_OVERLAPPEDWINDOW) | WS_POPUP;
        SetWindowLongW(child, GWL_STYLE, style as i32);
        let ex = GetWindowLongW(child, GWL_EXSTYLE) as u32;
        SetWindowLongW(child, GWL_EXSTYLE, ((ex & !(WS_EX_APPWINDOW | WS_EX_WINDOWEDGE)) | WS_EX_TOOLWINDOW) as i32);
        SetWindowLongPtrW(child, GWLP_HWNDPARENT, parent as isize);
        GetWindow(child, GW_OWNER) == parent
    }
}

fn rect(line: &str) -> Option<[i32; 4]> {
    let mut fields = line.split_whitespace();
    let mut values = [0; 4];
    for value in &mut values {
        *value = fields.next()?.parse().ok()?;
    }
    fields.next().is_none().then_some(values)
}

pub fn host(child: isize, cx: &mut App) {
    use futures::{StreamExt, channel::mpsc};
    let (tx, mut rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Some(bounds) = rect(&line) else { break };
            if tx.unbounded_send(bounds).is_err() { break }
        }
    });
    cx.spawn(async move |_cx| {
        if attach(child) {
            while let Some([x, y, width, height]) = rx.next().await {
                unsafe {
                    if width <= 0 || height <= 0 {
                        ShowWindow(child as *mut _, SW_HIDE);
                    } else if SetWindowPos(child as *mut _, std::ptr::null_mut(), x, y, width, height,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW) == 0 {
                        break;
                    }
                }
            }
        }
        // Closing the tab follows the ordinary scan cancellation and recycle-bin path.
        unsafe { PostMessageW(child as *mut _, WM_CLOSE, 0, 0); }
    }).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_matching_registration_is_ours() {
        let file = std::env::temp_dir().join(format!("rustytree-test-{}.json", std::process::id()));
        change(&file, true).unwrap();
        assert!(selected(&file));
        change(&file, false).unwrap();
        assert!(!file.exists());
        for text in [r#"{"id":"other","version":"1"}"#, r#"{"id":"rustytree","version":"0"}"#, "invalid"] {
            std::fs::write(&file, text).unwrap();
            assert!(!selected(&file));
            change(&file, false).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn an_update_keeps_the_choice_and_makes_none() {
        let dir = std::env::temp_dir().join(format!("rustytree-test-update-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("rustytree")).unwrap();
        let (file, installed) = (dir.join("disk-usage-v1.json"), dir.join("rustytree").join("installed.json"));
        let version = |v: &str| std::fs::write(&installed, serde_json::json!({"version": v, "exe": "rustytree.exe"}).to_string()).unwrap();
        version(VERSION);
        follow_update(&file).unwrap();
        assert!(!file.exists());
        for other in [r#"{"id":"other","version":"1"}"#, r#"{"id":"rustytree"}"#, "invalid"] {
            std::fs::write(&file, other).unwrap();
            follow_update(&file).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), other);
        }
        let before = r#"{"id":"rustytree","version":"0"}"#;
        std::fs::write(&file, before).unwrap();
        version("999999.1.1");
        follow_update(&file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        version(VERSION);
        follow_update(&file).unwrap();
        assert!(selected(&file));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn viewport_is_exactly_four_physical_coordinates() {
        assert_eq!(rect("240 90 810 615"), Some([240, 90, 810, 615]));
        assert_eq!(rect("0 0 0 0"), Some([0; 4]));
        assert_eq!(rect("2 3 4"), None);
        assert_eq!(rect("1 2 3 4 5"), None);
        assert_eq!(rect("1 2 * 4"), None);
    }
}
