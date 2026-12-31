//! Where the preview lies: across from what is pointed at, and not in the middle of the screen, where DirectLook puts it. From the tree that
//! is the middle of the map, from the map a place over the tree and the edge of the map, the same for every tile. It is chosen when the
//! preview opens: an open one does not run away from the pointer, for it can be clicked and scrolled.
//!
//! HOW, from outside: DirectLook makes its window hidden, draws the first picture and only then shows it, a tenth of a second later. In that
//! time the window is moved off the screens (a mere move is done at once; a new size has to wait for its own thread, which is busy until
//! after it is shown). There it gets its size, and then it comes to its place. So it is never seen anywhere else.
//! What somebody moves or resizes stays theirs: the next previews of this window open there.

use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_MOVESIZEEND, GWL_STYLE, GetClassNameW, GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowLongW, GetWindowRect, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WINEVENT_OUTOFCONTEXT, WS_THICKFRAME,
};

use crate::preview::Shared;

/// A rectangle on the screens, in their own pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Box {
    fn right(&self) -> i32 {
        self.x + self.w
    }

    fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn has(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    fn less(&self, by: i32) -> Box {
        Box { x: self.x + by, y: self.y + by, w: self.w - 2 * by, h: self.h - 2 * by }
    }

    fn within(&self, o: &Box) -> Box {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Box { x, y, w: self.right().min(o.right()) - x, h: self.bottom().min(o.bottom()) - y }
    }

    /// `size` in the middle of this one.
    fn middle(&self, (w, h): (i32, i32)) -> Box {
        Box { x: self.x + (self.w - w).div_euclid(2), y: self.y + (self.h - h).div_euclid(2), w, h }
    }

    fn from(r: &RECT) -> Box {
        Box { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }

    fn rect(&self) -> RECT {
        RECT { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// What the window knows when Space is pressed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub window: Box,
    /// The map, or the list that takes its place.
    pub map: Box,
    pub is_list: bool,
    pub pointer: (i32, i32),
    /// The free part of the window's screen.
    pub screen: Box,
    /// The window's scale: 1.5 at 150%.
    pub scale: f32,
}

/// DirectLook makes no smaller window.
const LEAST: (f32, f32) = (320., 180.);

/// `wish` made smaller, never larger, until it fits; its shape stays. `None`: there is no room for one that can be read.
fn fit(wish: (i32, i32), room: (i32, i32), scale: f32) -> Option<(i32, i32)> {
    let least = ((LEAST.0 * scale).ceil() as i32, (LEAST.1 * scale).ceil() as i32);
    if room.0 < least.0 || room.1 < least.1 {
        return None;
    }
    let s = (room.0 as f32 / wish.0.max(1) as f32).min(room.1 as f32 / wish.1.max(1) as f32).min(1.);
    let to = |v: i32, least: i32, most: i32| ((v as f32 * s).round() as i32).max(least).min(most);
    Some((to(wish.0, least.0, room.0), to(wish.1, least.1, room.1)))
}

fn clamp(b: Box, to: &Box) -> Box {
    let (w, h) = (b.w.min(to.w), b.h.min(to.h));
    Box { x: b.x.min(to.right() - w).max(to.x), y: b.y.min(to.bottom() - h).max(to.y), w, h }
}

/// Where it goes from the map: over the tree and a fifth of the map, for the tree alone makes pictures small. With the pointer on that
/// fifth, only over the tree. The left edge is the same for both, and so is the middle from top to bottom.
fn over_the_tree(s: &Spot, window: &Box, map: &Box) -> Box {
    let px = |v: f32| (v * s.scale).ceil() as i32;
    let edge = px(12.);
    // (a tree can be narrower than the smallest preview, which then goes over the edge of the map)
    let room = |w: i32| Box { x: window.x, w: w.max(px(LEAST.0) + 2 * edge).min(window.w), ..*map }.less(edge);
    let tree = map.x - window.x;
    let wide = room(tree + map.w / 5);
    // (a list has its names on that side)
    if s.is_list || wide.right() + px(8.) > s.pointer.0 { room(tree) } else { wide }
}

/// Where a preview goes that would like to be `wish` large.
pub fn place(s: &Spot, wish: (i32, i32)) -> Box {
    let px = |v: f32| (v * s.scale).round() as i32;
    let window = s.window.within(&s.screen);
    let map = s.map.within(&s.screen);
    let size_in = |room: &Box| fit(wish, (room.w, room.h), s.scale);
    let found = if map.has(s.pointer) {
        let room = over_the_tree(s, &window, &map);
        size_in(&room).map(|size| Box { x: room.x, ..room.middle(size) })
    } else {
        let room = map.less(px(12.));
        size_in(&room).map(|size| room.middle(size))
    };
    found.unwrap_or_else(|| {
        let room = window.less(px(24.));
        clamp(room.middle(size_in(&room).unwrap_or(((LEAST.0 * s.scale) as i32, (LEAST.1 * s.scale) as i32))), &s.screen)
    })
}

/// Where the window is now. `map` is in its own units, from its corner. `is_list`: a list is there instead of the map.
pub fn spot(window: isize, scale: f32, map: [f32; 4], is_list: bool) -> Option<Spot> {
    let (mut at, mut inside, mut pointer) = (POINT { x: 0, y: 0 }, unsafe { std::mem::zeroed::<RECT>() }, POINT { x: 0, y: 0 });
    unsafe {
        if GetClientRect(window as HWND, &mut inside) == 0 || ClientToScreen(window as HWND, &mut at) == 0 {
            return None;
        }
        GetCursorPos(&mut pointer);
    }
    let window = Box { x: at.x, y: at.y, w: inside.right, h: inside.bottom };
    let [x, y, w, h] = map.map(|v| (v * scale).round() as i32);
    let map = Box { x: at.x + x, y: at.y + y, w, h };
    let screen = unsafe { MonitorFromRect(&window.rect(), MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..unsafe { std::mem::zeroed() } };
    if unsafe { GetMonitorInfoW(screen, &mut info) } == 0 {
        return None;
    }
    Some(Spot { window, map, is_list, pointer: (pointer.x, pointer.y), screen: Box::from(&info.rcWork), scale })
}

pub fn outer(h: HWND) -> Option<Box> {
    let mut r = unsafe { std::mem::zeroed() };
    (unsafe { GetWindowRect(h, &mut r) } != 0).then(|| Box::from(&r))
}

/// The frame around what is seen: a window can be taken hold of a little outside of it.
fn frame(h: HWND, o: &Box) -> [i32; 4] {
    let (mut at, mut inside) = (POINT { x: 0, y: 0 }, unsafe { std::mem::zeroed::<RECT>() });
    if unsafe { GetClientRect(h, &mut inside) == 0 || ClientToScreen(h, &mut at) == 0 } {
        return [0; 4];
    }
    [at.x - o.x, at.y - o.y, o.right() - at.x - inside.right, o.bottom() - at.y - inside.bottom].map(|v| v.clamp(0, 64))
}

/// A place that no screen shows.
fn away(size: (i32, i32)) -> (i32, i32) {
    let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| unsafe { GetSystemMetrics(m) });
    (x + (w - size.0) / 2, y + h + 200)
}

fn is_on_a_screen(b: &Box) -> bool {
    !unsafe { MonitorFromRect(&b.rect(), MONITOR_DEFAULTTONULL) }.is_null()
}

fn is_preview(h: HWND) -> bool {
    // (not a "Save as" of it, nor a tip: those have another class or no edge to resize them by)
    let mut name = [0u16; 32];
    let n = unsafe { GetClassNameW(h, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize]) == "GPUI::Window" && unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & WS_THICKFRAME != 0
}

thread_local! {
    static HEARD: std::cell::RefCell<Vec<(u32, isize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "system" fn hear(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    // (0: the window itself, and not its caret or a bar)
    if object == 0 && !h.is_null() {
        HEARD.with_borrow_mut(|v| v.push((event, h as isize)));
    }
}

/// Looks after the windows of the preview's process `pid`, for as long as it is the preview.
pub fn look_after(shared: Arc<Shared>, pid: u32) {
    std::thread::spawn(move || {
        let hook = |from, to| unsafe { SetWinEventHook(from, to, std::ptr::null_mut(), Some(hear), pid, 0, WINEVENT_OUTOFCONTEXT) };
        let hooks = [hook(EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE), hook(EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND)];
        let (mut coming, mut ours): (Option<(isize, Option<Spot>)>, isize) = (None, 0);
        let mut closed: Option<Instant> = None;
        loop {
            // (closed before it was there, it can still show itself for a moment on its way out: then it stays where nobody sees it)
            if closed.is_none() && shared.pid.load(SeqCst) != pid {
                closed = Some(Instant::now());
            }
            if closed.is_some_and(|c| ours != 0 && coming.is_none() || c.elapsed() > Duration::from_secs(5)) {
                break;
            }
            unsafe {
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, if coming.is_some() { 4 } else { 200 }, QS_ALLINPUT);
                let mut m: MSG = std::mem::zeroed();
                while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            for (event, h) in HEARD.take() {
                if event == EVENT_SYSTEM_MOVESIZEEND {
                    if h == ours && unsafe { IsZoomed(h as HWND) } == 0 {
                        *shared.own.lock().unwrap() = outer(h as HWND);
                    }
                } else if coming.is_none() && h != ours && is_preview(h as HWND) {
                    // (closed: the place that waits now is the next one's)
                    let spot = if closed.is_none() { shared.spot.lock().unwrap().take() } else { None };
                    if spot.is_some() || closed.is_some() {
                        (coming, ours) = (Some((h, spot)), h);
                    }
                }
            }
            let Some((h, s)) = coming else { continue };
            let window = h as HWND;
            let Some(now) = outer(window).filter(|_| unsafe { IsWindow(window) } != 0) else {
                coming = None;
                continue;
            };
            if unsafe { IsWindowVisible(window) } != 0 {
                if let Some(s) = s.filter(|_| closed.is_none()) {
                    settle(window, now, &s, *shared.own.lock().unwrap());
                }
                coming = None;
            } else if is_on_a_screen(&now) {
                // (moved at once; the answer comes only when its thread has time, so another one waits for it. DirectLook puts the window
                // back once while it makes it: then this comes again)
                let (x, y) = away((now.w, now.h));
                std::thread::spawn(move || unsafe { SetWindowPos(h as HWND, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING) });
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        hooks.into_iter().filter(|h| !h.is_null()).for_each(|h| _ = unsafe { UnhookWinEvent(h) });
    });
}

/// It is shown, where nobody sees it: first its size, then its place.
fn settle(h: HWND, now: Box, s: &Spot, own: Option<Box>) {
    if unsafe { IsZoomed(h) != 0 || IsIconic(h) != 0 } {
        return;
    }
    let [l, t, r, b] = frame(h, &now);
    // (it was made for the pointer's screen, which can have another scale)
    let to_ours = s.scale * 96. / unsafe { GetDpiForWindow(h) }.max(1) as f32;
    let wish = [now.w - l - r, now.h - t - b].map(|v| (v as f32 * to_ours).round() as i32);
    let to = own.filter(is_on_a_screen).unwrap_or_else(|| {
        let p = place(s, (wish[0], wish[1]));
        Box { x: p.x - l, y: p.y - t, w: p.w + l + r, h: p.h + t + b }
    });
    let quiet = SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe {
        SetWindowPos(h, std::ptr::null_mut(), 0, 0, to.w, to.h, quiet | SWP_NOMOVE);
        // (on a screen of another scale it takes another size by itself: asked again)
        for _ in 0..3 {
            if outer(h) == Some(to) {
                break;
            }
            SetWindowPos(h, std::ptr::null_mut(), to.x, to.y, to.w, to.h, quiet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Box = Box { x: 0, y: 0, w: 1920, h: 1040 };
    const WINDOW: Box = Box { x: 100, y: 50, w: 1300, h: 800 };
    const MAP: Box = Box { x: 590, y: 180, w: 800, h: 570 };

    /// Pictures lying and standing, large and small, and a square.
    const WISHES: [(i32, i32); 5] = [(1600, 900), (700, 1000), (734, 457), (400, 300), (900, 900)];

    fn at(pointer: (i32, i32)) -> Spot {
        Spot { window: WINDOW, map: MAP, is_list: false, pointer, screen: SCREEN, scale: 1. }
    }

    fn inside(a: &Box, b: &Box) -> bool {
        a.within(b) == *a
    }

    /// 15 places here and there on the map, from `left` (of 1) on.
    fn tiles(map: &Box, left: f32) -> Vec<(i32, i32)> {
        let x = map.x + (map.w as f32 * left) as i32;
        (0..15).map(|i| (x + (map.right() - x) * (i * 7 % 15 * 2 + 1) / 30, map.y + map.h * (i * 4 % 15 * 2 + 1) / 30)).collect()
    }

    #[test]
    fn from_the_tree_it_lies_in_the_middle_of_the_map() {
        assert_eq!(place(&at((200, 300)), (400, 300)), Box { x: 790, y: 315, w: 400, h: 300 });
        // (no larger than the map, and in its own shape)
        let p = place(&at((200, 300)), (1600, 900));
        assert!(inside(&p, &MAP) && (p.w as f32 / p.h as f32 - 16. / 9.).abs() < 0.01);
    }

    #[test]
    fn from_the_map_it_has_one_place_whatever_is_pointed_at() {
        // a window, a large one, a small one, 150%, a narrow tree and a wide one
        let all = [
            at((0, 0)),
            Spot { window: SCREEN, map: Box { x: 700, y: 140, w: 1200, h: 800 }, ..at((0, 0)) },
            Spot { window: Box { w: 760, h: 520, ..WINDOW }, map: Box { x: 460, y: 200, w: 390, h: 270 }, ..at((0, 0)) },
            Spot { window: Box { w: 1700, h: 950, ..WINDOW }, map: Box { x: 700, y: 250, w: 1080, h: 650 }, scale: 1.5, ..at((0, 0)) },
            Spot { map: Box { x: 320, w: 1070, ..MAP }, ..at((0, 0)) },
            Spot { map: Box { x: 960, w: 430, ..MAP }, ..at((0, 0)) },
        ];
        for s in all {
            for wish in WISHES {
                let places: Vec<Box> = tiles(&s.map, 0.25).into_iter().map(|pointer| place(&Spot { pointer, ..s }, wish)).collect();
                assert!(places.iter().all(|p| *p == places[0]), "{places:?}");
                // on the fifth that it would cover: the same left edge and middle, narrower, and the pointer stays free
                let near = place(&Spot { pointer: (s.map.x + s.map.w / 10, s.map.y + 20), ..s }, wish);
                assert!(near.x == places[0].x && (2 * near.y + near.h - 2 * places[0].y - places[0].h).abs() <= 2 && near.w <= places[0].w, "{near:?} {places:?}");
                if (s.map.x - s.window.x) as f32 >= (LEAST.0 + 24.) * s.scale {
                    assert!(near.right() <= s.map.x, "{near:?}");
                }
            }
        }
        // a lying picture gets wider by the fifth
        assert_eq!([(1300, 300), (600, 300)].map(|pointer| place(&at(pointer), (1600, 900)).w), [490 + 160 - 24, 490 - 24]);
    }

    #[test]
    fn from_a_list_it_goes_only_over_the_tree() {
        for pointer in tiles(&MAP, 0.) {
            assert_eq!(place(&Spot { is_list: true, ..at(pointer) }, (1600, 900)).right(), MAP.x - 12);
        }
    }

    #[test]
    fn a_map_with_no_room_leaves_it_the_window() {
        let s = Spot { map: Box { w: 250, ..MAP }, ..at((200, 300)) };
        assert_eq!(place(&s, (400, 300)), Box { x: 550, y: 300, w: 400, h: 300 });
        assert!(inside(&place(&s, (3000, 2000)), &WINDOW));
        // (in a tiny window it goes over the edge, but not off the screen)
        assert!(inside(&place(&Spot { window: Box { x: 0, y: 0, w: 200, h: 150 }, ..s }, (400, 300)), &SCREEN));
    }

    #[test]
    fn a_larger_scale_needs_more_room() {
        assert_eq!((fit((900, 600), (400, 300), 1.), fit((900, 600), (400, 300), 1.5)), (Some((400, 267)), None));
        assert_eq!(fit((100, 100), (900, 900), 1.5), Some((480, 270)));
        assert_eq!(fit((500, 400), (900, 900), 1.), Some((500, 400)));
    }
}
