#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! RustyTree: where the space of a drive or a folder goes. A rustyfiles add-on, a program of its own.

mod age;
mod aim;
mod ask;
mod basket;
mod beside;
mod cloud;
mod copies;
mod fetch;
mod flow;
mod folders;
mod hand;
mod kept;
mod lang;
mod lit;
mod look;
mod model;
mod news;
mod older;
mod paint;
mod page;
mod preview;
mod putback;
mod queue;
mod ready;
mod recycle;
mod settings;
mod shade;
mod spots;
mod swap;
mod text;
mod updates;
mod view;
mod wheel_pan;
mod win;

use std::path::PathBuf;
use std::time::Duration;

use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, point, px, size};

/// What the command line says. What is not known is passed over: a later rustyfiles may say more.
#[derive(Default, Debug, PartialEq)]
pub struct Args {
    pub folder: Option<PathBuf>,
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// Read the drive's file table (the program was started as administrator for it).
    pub fast: bool,
    pub uninstall: bool,
    /// Begin with the settings open.
    pub settings: bool,
    pub page: Option<String>,
    /// Only put the entry into the right-click menu ("on") or take it out ("off"), without a window.
    pub menu: Option<String>,
    /// Started by the version before it, by that process, which waits until the window is there.
    pub updated: Option<u32>,
}

fn args(list: impl Iterator<Item = std::ffi::OsString>) -> Args {
    let mut a = Args::default();
    let mut list = list.peekable();
    while let Some(x) = list.next() {
        match x.to_str() {
            Some("--theme") => a.theme = list.next().map(|v| v.to_string_lossy().into_owned()),
            Some("--lang") => a.lang = list.next().map(|v| v.to_string_lossy().into_owned()),
            Some("--fast") => a.fast = true,
            Some("--uninstall") => a.uninstall = true,
            Some("--settings") => a.settings = true,
            Some("--rustyfiles-page-v1") => a.page = Some(list.next().unwrap_or_default().to_string_lossy().into_owned()),
            Some("--menu") => a.menu = Some(list.next().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default()),
            Some(s) if s.starts_with("--updated=") => a.updated = s["--updated=".len()..].parse().ok(),
            Some(s) if s.starts_with("--") => {}
            // (`C:` alone would be the folder a program is in on that drive; `.` at the end comes from the menu entry)
            Some(s) if s.len() == 2 && s.ends_with(':') => a.folder = Some(format!("{s}\\").into()),
            _ => {
                let p: PathBuf = PathBuf::from(x).components().collect();
                // (a whole path stays as it is: Windows would cut a dot at its end)
                a.folder = Some(if p.is_absolute() { p } else { std::path::absolute(&p).unwrap_or(p) });
            }
        }
    }
    a
}

/// `--menu on` and `--menu off`: for rustyfiles, which shows the switch in its own settings. Whether it worked.
fn change_menu(how: &str, language: Option<&str>) -> bool {
    if !matches!(how, "on" | "off") {
        return false;
    }
    let mut s = settings::Settings::load();
    let r = match how {
        "on" => {
            let language = language.filter(|c| *c != "system").map(String::from).or_else(|| Some(s.language.clone()).filter(|c| !c.is_empty()));
            let language = language.or_else(|| Some(look::Look::parse(&std::fs::read_to_string(look::file()?).ok()?)?.language));
            lang::set(&language.unwrap_or_default());
            win::enter_menu(lang::say("Scan with RustyTree"))
        }
        _ => win::leave_menu(),
    };
    // (answered with this: the first start does not ask again)
    if r.is_ok() && !s.menu_asked {
        s.menu_asked = true;
        // (put in by rustyfiles before the first start: that is no update)
        if s.version.is_empty() {
            s.version = env!("CARGO_PKG_VERSION").into();
        }
        s.chosen_now().save();
    }
    r.is_ok()
}

fn main() {
    win::remember_who_started_it();
    let a = args(std::env::args_os().skip(1));
    if a.uninstall {
        let ok = win::leave_menu().is_ok();
        std::process::exit(!ok as i32);
    }
    if let Some(how) = &a.menu {
        std::process::exit(!change_menu(how, a.lang.as_deref()) as i32);
    }
    if let Some(owner) = a.page.clone() {
        page::request(owner);
    }
    gpui_platform::application().with_assets(rf_ui::IconAssets).run(move |cx| {
        let s = settings::Settings::load();
        let l = view::first_look(&a, cx);
        view::set_language(&s, &l);
        view::set_theme(&l, cx);
        rf_ui::init(cx, rf_ui::Interface::Viewer);
        let bounds = match s.window {
            Some([x, y, w, h]) => Bounds::new(point(px(x), px(y)), size(px(w.max(720.)), px(h.max(420.)))),
            None => Bounds::centered(None, size(px(1320.), px(820.)), cx),
        };
        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(720.), px(420.))),
            window_background: l.material,
            ..rf_ui::title_bar::window_options()
        };
        if page::embedded() {
            options.show = false;
            options.focus = false;
            options.titlebar = Some(gpui::TitlebarOptions::default());
            options.is_resizable = false;
            options.is_minimizable = false;
            options.window_min_size = None;
            options.window_background = gpui::WindowBackgroundAppearance::Opaque;
        }
        let opened = rf_ui::root::open(options, cx, move |window, cx| {
            window.set_window_title("RustyTree");
            cx.new(|cx| view::View::new(a, s, window, cx))
        });
        if let Err(e) = &opened {
            eprintln!("no window: {e:#}");
            cx.quit();
        }
        // (should the end below ever not be reached, the program ends all the same: nobody could see that it still runs)
        cx.on_window_closed(|cx, _| if cx.windows().is_empty() { recycle::end_after(Duration::from_secs(2)) }).detach();
        if page::embedded() {
            if let Ok((handle, _)) = opened {
                match handle.update(cx, |_, window, _| view::hwnd(window)) {
                    Ok(child) if child != 0 => page::host(child, cx),
                    _ => cx.quit(),
                }
            }
        } else {
            cx.activate(true);
        }
    });
    recycle::wait_until_done();
    // The scan only reads, so nobody waits for its last folders. (Windows does: a program whose thread still waits for a busy hard disk
    // stays in the Task Manager, probably until that has answered: sixteen seconds at most in our trials. And only here is its window
    // sure to be gone: GPUI tells that a window is closed while it is still on the screen, and one ended there could stay as long.)
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_read_and_the_unknown_passed_over() {
        let read = |l: &[&str]| args(l.iter().map(|s| s.into()));
        let a = read(&["--theme", "dark", "--lang", "pl", "--new-thing", r"D:\a b\."]);
        assert_eq!((a.theme.as_deref(), a.lang.as_deref(), a.folder), (Some("dark"), Some("pl"), Some(r"D:\a b".into())));
        assert_eq!(read(&["c:"]).folder, Some(r"c:\".into()));
        assert_eq!(read(&[r"C:\.", "--fast"]), Args { folder: Some(r"C:\".into()), fast: true, ..Default::default() });
        assert!(read(&["--uninstall"]).uninstall);
        assert_eq!(read(&["--settings"]), Args { settings: true, ..Default::default() });
        assert_eq!(read(&["--menu", "on", "--lang", "pl"]), Args { menu: Some("on".into()), lang: Some("pl".into()), ..Default::default() });
        assert_eq!(read(&[r"C:\a", "--updated=12"]), Args { folder: Some(r"C:\a".into()), updated: Some(12), ..Default::default() });
        assert_eq!(read(&["--updated=x"]), Args::default());
        // (with nothing after it there is still no window)
        assert_eq!(read(&["--menu"]).menu.as_deref(), Some(""));
        assert!(!change_menu("", None) && !change_menu("maybe", None));
        let here = std::env::current_dir().unwrap();
        assert_eq!((read(&["a folder"]).folder, read(&["."]).folder), (Some(here.join("a folder")), Some(here)));
    }
}
