//! The first screen: what to scan, before anything was scanned or after a scan that failed. The window has its later shape already: the
//! drives are listed where the tree will be, and lie on the map with what is used and what is free, so nothing jumps when a scan begins.

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use rustytree_scan::map::squarify;

use super::*;

/// So long a drive may take to answer before a line says that it is being waited for.
const LATE: Duration = Duration::from_millis(400);

/// The least side of a drive's tile: its letter can be read, and it can be hit. (Beside 20 TB a memory stick would be a hair line.)
const LEAST: f32 = 30.;

/// The width of the bar with its percents in the list.
const BAR: f32 = 150.;

/// From so wide on the map lies beside the list, else under it.
const BESIDE: f32 = 700.;

/// What can be chosen here, with the pointer or the keys.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Stop {
    /// The buttons under the question about newer versions: yes, no, and not now.
    Newer(Option<bool>),
    Drive(PathBuf),
    /// The scan of its file table.
    Fast(PathBuf),
    Recent(PathBuf),
    Folder,
    Settings,
    Bin,
}

#[derive(Default)]
pub(super) struct State {
    /// What the pointer is on or the keys came to: lit in the list and on the map.
    at: Option<Stop>,
    list: ScrollHandle,
    /// The drives that have not answered yet, and since when.
    asked: Vec<(PathBuf, bool, std::time::Instant)>,
}

#[derive(Clone, Copy)]
enum To {
    Next,
    Before,
    Down,
    Up,
    /// From a drive to its fast scan, and back.
    Beside,
    Back,
}

/// All that Tab goes through, in its order. `asks`: with the question over the list. `drives`: each with whether it has a fast scan.
fn stops(asks: bool, drives: impl Iterator<Item = (PathBuf, bool)>, recent: impl Iterator<Item = PathBuf>, admin: bool) -> Vec<Stop> {
    let mut all = Vec::new();
    all.extend([Some(true), Some(false), None].map(Stop::Newer).into_iter().filter(|_| asks));
    for (root, fast) in drives {
        all.push(Stop::Drive(root.clone()));
        all.extend(fast.then_some(Stop::Fast(root)));
    }
    all.extend(recent.map(Stop::Recent));
    all.extend((!admin).then_some(Stop::Folder));
    all.push(Stop::Settings);
    all.extend(recycle::DELETING.then_some(Stop::Bin));
    all
}

/// Where a key leads from `now`. Up and down go from line to line, Tab through everything and around.
fn step(all: &[Stop], now: Option<&Stop>, to: To) -> Option<Stop> {
    let is_line = |s: &&Stop| matches!(s, Stop::Drive(_) | Stop::Recent(_));
    let is_top = |s: &Stop| matches!(s, Stop::Newer(_) | Stop::Folder | Stop::Settings | Stop::Bin);
    let Some(i) = now.and_then(|n| all.iter().position(|s| s == n)) else {
        return if let To::Before = to { all.last() } else { all.first() }.cloned();
    };
    let next = match to {
        To::Next => all.get((i + 1) % all.len()),
        To::Before => all.get((i + all.len() - 1) % all.len()),
        // (these buttons are over the list)
        To::Down if is_top(&all[i]) => all.iter().find(is_line),
        To::Up if is_top(&all[i]) => None,
        To::Down => all[i + 1..].iter().find(is_line),
        // (right before a fast scan is its own drive)
        To::Up => all[..if let Stop::Fast(_) = all[i] { i - 1 } else { i }].iter().rev().find(is_line),
        To::Beside => all.get(i + 1).filter(|s| matches!(s, Stop::Fast(_)) || is_top(&all[i]) && is_top(s)),
        To::Back => i.checked_sub(1).map(|b| &all[b]).filter(|b| matches!(all[i], Stop::Fast(_)) || is_top(&all[i]) && is_top(b)),
    };
    next.or(Some(&all[i])).cloned()
}

/// What is chosen after the pointer came to `s` or left it. The button of the fast scan lies in its drive's line and on its tile, and the
/// two tell of it in no order to rely on.
fn pointed(now: Option<Stop>, s: &Stop, on: bool) -> Option<Stop> {
    match (s, now) {
        (Stop::Drive(p), Some(Stop::Fast(f))) if on && *p == f => Some(Stop::Fast(f)),
        (s, _) if on => Some(s.clone()),
        (Stop::Fast(p), Some(Stop::Fast(f))) if *p == f => Some(Stop::Drive(f)),
        (Stop::Drive(p), Some(Stop::Fast(f))) if *p == f => None,
        (s, now) => now.filter(|n| n != s),
    }
}

fn letter(root: &Path) -> String {
    root.to_string_lossy().trim_end_matches('\\').to_string()
}

fn used(d: &Drive) -> u64 {
    d.all.saturating_sub(d.free)
}

fn part(d: &Drive) -> f32 {
    (used(d) as f64 / d.all.max(1) as f64) as f32
}

/// Less than a tenth is free: from there on Windows marks a drive too.
fn is_nearly_full(d: &Drive) -> bool {
    d.free < d.all / 10
}

/// Each drive's place in `area`, by its size, with room for about `least` each way also for the smallest. The number is the drive's.
fn places_of(sizes: &[u64], area: map::Rect, least: f32) -> Vec<(usize, map::Rect)> {
    let sum = sizes.iter().map(|&s| s as f64).sum::<f64>();
    let floor = (sum * (least * least / area.area().max(1.)) as f64).min(sum / (4 * sizes.len().max(1)) as f64) as u64;
    let mut order: Vec<(u64, NodeId)> = sizes.iter().enumerate().map(|(i, &s)| (s.max(floor), i as NodeId)).collect();
    order.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out = Vec::new();
    squarify(&order, area, 1., |k, r| out.push((order[k].1 as usize, r)));
    out
}

/// How wide a word is, about, and rather more. (Tamil and Khmer signs are wider than Latin ones, Chinese and Japanese twice as wide.)
pub(super) fn about_wide(s: &str) -> f32 {
    s.chars().map(|c| match c as u32 { 0x2E80.. => 13.5, 0x0900..0x1E00 => 9., _ => 6.6 }).sum()
}

/// What there is room for in a list so wide, beside the names: the free space with a title so wide (cut only where the names would be),
/// the bar, and the words on a `button` so wide.
fn columns(wide: f32, title: f32, button: f32) -> (f32, bool, bool) {
    // (the edges, the icon, the shield, and the gaps between all of them)
    let left = wide - 30. - 26. - 10. - 42.;
    let free = title.min(left - 100.).max(78.);
    // (the least of a name beside a bar)
    let left = left - free - 130.;
    let bar = left >= BAR + 10.;
    (free, bar, bar && left - (BAR + 10.) >= button - 32.)
}

impl View {
    /// Whether there is nothing to show but this screen.
    pub(super) fn is_first(&self) -> bool {
        self.tree.is_none() || matches!(self.outcome, Some(Err(_)))
    }

    /// Asks every drive by itself, off this thread: one that sleeps, or is away in the network, holds up neither the window nor the others.
    pub(super) fn read_drives(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let roots = cx.background_spawn(async { win::roots() }).await;
            let answers = this.update(cx, |v, cx| {
                v.drives.retain(|d| roots.iter().any(|r| r.0 == d.root));
                // (one that still has not answered is not asked once more)
                let new: Vec<_> = roots.into_iter().filter(|r| !v.first.asked.iter().any(|a| a.0 == r.0)).collect();
                let now = std::time::Instant::now();
                v.first.asked.extend(new.iter().map(|r| (r.0.clone(), r.1, now)));
                cx.notify();
                new.into_iter().map(|(root, _)| cx.background_spawn(async move {
                    let d = win::drive(&root);
                    (root, d)
                })).collect::<FuturesUnordered<_>>()
            });
            let Ok(mut answers) = answers else { return };
            while let Some((root, d)) = answers.next().await {
                let told = this.update(cx, |v, cx| {
                    v.first.asked.retain(|a| a.0 != root);
                    v.drives.retain(|o| o.root != root);
                    v.drives.extend(d);
                    v.drives.sort_by(|a, b| a.root.cmp(&b.root));
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        }).detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LATE + Duration::from_millis(50)).await;
            let _ = this.update(cx, |v, cx| if !v.first.asked.is_empty() { cx.notify() });
        }).detach();
    }

    pub(super) fn is_fast(&self, d: &Drive) -> bool {
        d.fixed && d.fs == "NTFS" && !self.admin
    }

    /// The scan of a drive's file table, which needs administrator rights: a window of its own.
    pub(super) fn scan_fast(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.over = None;
        cx.spawn(async move |_, cx| {
            // (the new window takes over; this one stays when the user says no)
            if cx.background_spawn(async move { win::restart_as_admin(&root) }).await {
                let _ = cx.update(|cx| cx.quit());
            }
        }).detach();
        cx.notify();
    }

    /// The folders scanned last. (A drive is in the list as long as it is there.)
    fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.settings.recent.iter().filter(|r| r.parent().is_some() || r.components_drive().is_none_or(|d| d.len() != 2))
    }

    /// The drives that should have answered by now.
    fn late(&self) -> impl Iterator<Item = &(PathBuf, bool, std::time::Instant)> {
        self.first.asked.iter().filter(|a| a.2.elapsed() >= LATE && !self.drives.iter().any(|d| d.root == a.0))
    }

    fn do_stop(&mut self, s: Stop, cx: &mut Context<Self>) {
        match s {
            Stop::Drive(p) | Stop::Recent(p) => self.scan_folder(p, cx),
            Stop::Fast(p) => self.scan_fast(p, cx),
            Stop::Folder => self.pick_folder(cx),
            Stop::Settings => self.settings_or_not(cx),
            Stop::Bin => self.open_bin(cx),
            Stop::Newer(yes) => self.answer_newer(yes, cx),
        }
    }

    fn go_first(&mut self, to: To, cx: &mut Context<Self>) {
        let all = stops(self.asks_for_newer(), self.drives.iter().map(|d| (d.root.clone(), self.is_fast(d))), self.recent().cloned(), self.admin);
        self.first.at = step(&all, self.first.at.as_ref(), to);
        self.hand.types();
        // (between the drives and the folders are the drives waited for, and a title)
        let line = match &self.first.at {
            Some(Stop::Drive(p) | Stop::Fast(p)) => self.drives.iter().position(|d| d.root == *p),
            Some(Stop::Recent(p)) => self.recent().position(|r| r == p).map(|i| self.drives.len() + self.late().count() + 1 + i),
            _ => None,
        };
        line.iter().for_each(|&i| self.first.list.scroll_to_item(i));
        cx.notify();
    }

    /// The keys of this screen; false for one that is none of them.
    pub(super) fn first_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &e.keystroke;
        if k.key == "tab" && !(gpui::Modifiers { shift: false, ..k.modifiers }).modified() {
            self.go_first(if k.modifiers.shift { To::Before } else { To::Next }, cx);
            return true;
        }
        if k.modifiers.modified() {
            return false;
        }
        let (beside, back) = if gpui::layout_rtl() { ("left", "right") } else { ("right", "left") };
        let to = match k.key.as_str() {
            "down" => To::Down,
            "up" => To::Up,
            key if key == beside => To::Beside,
            key if key == back => To::Back,
            "enter" | "space" => {
                // (not one still held down from a question before)
                if let Some(s) = self.first.at.clone().filter(|_| !e.is_held) {
                    self.do_stop(s, cx);
                }
                return true;
            }
            _ => return false,
        };
        self.go_first(to, cx);
        true
    }

    /// The frame around what the keys came to. Its place is always there, so nothing moves.
    fn ring(&self, s: &Stop, usual: Hsla) -> Hsla {
        if self.is_first_at(s) { self.look.accent } else { usual }
    }

    /// The keys came to it.
    pub(super) fn is_first_at(&self, s: &Stop) -> bool {
        self.hand.by_keys() && self.first.at.as_ref() == Some(s)
    }

    /// It is lit under the pointer.
    fn lights(&self, d: Stateful<Div>, s: Stop, cx: &Context<Self>) -> Stateful<Div> {
        d.on_hover(cx.listener(move |v, on: &bool, _, cx| {
            v.first.at = pointed(v.first.at.take(), &s, *on);
            cx.notify();
        }))
    }

    /// And what is done when it is pressed.
    pub(super) fn stops_at(&self, d: Stateful<Div>, s: Stop, cx: &Context<Self>) -> Stateful<Div> {
        let does = s.clone();
        self.lights(d, s, cx).on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            v.do_stop(does.clone(), cx);
        }))
    }

    pub(super) fn first(&self, window: &Window, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let size = window.viewport_size();
        let (wide, high) = (f32::from(size.width), f32::from(size.height));
        let (folder, settings) = (say("Choose a folder…"), say("Settings"));
        // (where the words have no room, that of the settings goes first)
        let room = wide / l.text - 28. - about_wide(say("What to scan")) * 1.25 - if self.admin { 0. } else { about_wide(folder) + 58. };
        let labelled = room >= about_wide(settings) + 58.;
        let folder_short = room < 40.;
        let to_folder = self.button("first-folder", Some(I::FolderOpen), if folder_short { "" } else { folder }, true).bg(l.card).border_1().border_color(self.ring(&Stop::Folder, l.border))
            .when(folder_short, |d| d.tooltip(Self::tip(folder)));
        let to_settings = self.settings_button(labelled, cx).bg(l.card).border_1().border_color(self.ring(&Stop::Settings, l.border));
        let bar = h_flex().flex_shrink_0().h(self.px(46.)).px(px(10.)).gap(px(8.))
            .child(div().flex_1().min_w_0().px(px(8.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(self.px(15.)).font_weight(FontWeight::SEMIBOLD).child(say("What to scan")))
            .when(!self.admin, |d| d.child(self.stops_at(to_folder, Stop::Folder, cx)))
            .child(self.lights(to_settings, Stop::Settings, cx));
        let problem = self.outcome.as_ref().and_then(|o| o.as_ref().err()).map(|e| {
            let what = format!("{}: {e}", self.root.as_deref().unwrap_or(Path::new("")).display()).replace(char::is_control, " ");
            h_flex().flex_shrink_0().px(px(14.)).py(px(8.)).gap(px(10.)).border_b_1().border_color(l.divider)
                .child(Icon::new(I::TriangleAlert).size(self.px(16.)).text_color(l.danger)).child(div().flex_1().min_w_0().text_color(l.danger).child(what))
                .child(self.button("first-again", Some(I::RefreshCw), say("Scan again"), true).on_click(cx.listener(|v, _, _, cx| v.scan_again(cx))))
        });
        let (question, asked_high) = self.newer_question(wide / l.text, cx).unzip();
        // (reckoned: what is over and under the list and the map)
        let bars = if crate::page::embedded() { 0. } else { rf_ui_bar() } + (46. + 44. + 28.) * l.text + 2. + self.lines_over() + if problem.is_some() { 47. * l.text } else { 0. } + asked_high.unwrap_or(0.) * l.text;
        let high = (high - bars).max(1.);
        let body = if wide / l.text >= BESIDE {
            let split = self.split();
            let list = v_flex().w(relative(split)).h_full().flex_shrink_0().min_w_0().child(self.first_list(wide * split / l.text, cx));
            let edge = div().w(px(5.)).flex_shrink_0().child(div().w(px(1.)).h_full().bg(l.divider));
            let map = div().flex_1().min_w_0().h_full().child(self.first_map(wide * (1. - split) - 5., high, cx));
            let body = h_flex().flex_1().min_h_0().items_stretch();
            if self.settings.tree_right { body.child(map).child(edge).child(list) } else { body.child(list).child(edge).child(map) }
        } else {
            // (as in a tab beside another one: the map under the list, and no map where it would be a strip)
            let all = self.list_high() * l.text;
            let map = (high - all).max(high * 0.45);
            let list = |d: Div| d.min_h_0().child(self.first_list(wide / l.text, cx));
            let body = v_flex().flex_1().min_h_0();
            if map < 180. * l.text { body.child(list(v_flex().flex_1())) } else {
                body.child(list(v_flex().flex_shrink_0().h(px(high - map)))).child(div().flex_shrink_0().h(px(1.)).w_full().bg(l.divider))
                    .child(div().flex_1().min_h_0().child(self.first_map(wide, map - 1., cx)))
            }
        };
        let busy = self.fetching.is_some();
        let strip = if busy { self.strip(cx) } else {
            h_flex().flex_shrink_0().h(self.px(44.)).px(px(12.)).border_t_1().border_color(l.divider).bg(l.content).child(div().flex_1()).child(self.lights(self.bin_button(cx).border_1().border_color(self.ring(&Stop::Bin, gpui::transparent_black())), Stop::Bin, cx))
        };
        // (what the last line says of a scan is no news of one that failed)
        let foot = if self.tree.is_none() { self.foot(cx) } else { div().flex_shrink_0().h(self.px(28.)).border_t_1().border_color(l.divider) };
        v_flex().flex_1().min_h_0().child(bar).child(div().flex_shrink_0().h(px(2.)).w_full().bg(l.divider)).children(self.moving_lines(cx)).children(problem).children(question)
            .child(body).when(recycle::DELETING, |d| d.child(strip)).child(foot)
    }

    /// The label may be cut where there is no room, the letter never.
    fn drive_name(&self, d: &Drive) -> Div {
        let at = letter(&d.root);
        let row = h_flex().min_w_0().gap(px(4.)).whitespace_nowrap();
        if d.label.is_empty() {
            return row.child(at);
        }
        row.child(div().min_w_0().overflow_hidden().text_ellipsis().child(d.label.clone())).child(div().flex_shrink_0().child(format!("({at})")))
    }

    /// All there is to say about a drive, for where there is no room for it.
    fn drive_words(d: &Drive) -> String {
        let at = letter(&d.root);
        let mut s = if d.label.is_empty() { at } else { format!("{} ({at})", d.label) };
        if !d.fs.is_empty() {
            s += &format!(" · {}", d.fs);
        }
        s += &format!("\n{}: {} ({})\n{}", say("Used space"), text::size(used(d)), text::percent(used(d), d.all), free_words(d));
        if is_nearly_full(d) {
            s += &format!("\n{}", say("Almost full"));
        }
        s
    }

    fn fast_button(&self, id: &'static str, d: &Drive, words: bool, cx: &Context<Self>) -> Stateful<Div> {
        let s = Stop::Fast(d.root.clone());
        let ring = self.ring(&s, if words { self.look.border } else { gpui::transparent_black() });
        let button = self.button("fast", Some(I::ShieldCheck), if words { say("Fast scan") } else { "" }, true).border_1().border_color(ring);
        let tip = say("Faster: reads the drive's file table. Windows asks for administrator rights.");
        let tip = if words { tip.to_string() } else { format!("{}\n{tip}", say("Fast scan")) };
        self.stops_at(div().id(format!("{id} {}", letter(&d.root))).flex_shrink_0().child(button).tooltip(Self::tip(tip)), s, cx)
    }

    /// Lit in both places when the pointer or the keys are on the drive, or on its button.
    fn is_lit(&self, d: &Drive) -> bool {
        matches!(&self.first.at, Some(Stop::Drive(p) | Stop::Fast(p)) if *p == d.root)
    }

    fn fill(&self, d: &Drive) -> Hsla {
        if is_nearly_full(d) { self.look.caution() } else { self.look.accent }
    }

    fn full_sign(&self) -> Icon {
        Icon::new(I::TriangleAlert).size(self.px(14.)).text_color(self.look.caution())
    }

    /// How high the list would be with nothing to scroll.
    fn list_high(&self) -> f32 {
        let recent = self.recent().count();
        32. + 10. + 38. * (self.drives.len() + self.late().count()) as f32 + if recent > 0 { 38. + 30. * recent as f32 } else { 0. }
    }

    fn first_list(&self, wide: f32, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let clear = gpui::transparent_black();
        let button = about_wide(say("Fast scan")) + 48.;
        let (free, bar, words) = columns(wide, about_wide(say("Free space")), button);
        let shields = self.drives.iter().any(|d| self.is_fast(d));
        let last = self.px(if words { button } else { 32. });
        let head = |s: &'static str| div().overflow_hidden().text_ellipsis().child(s);
        let heads = h_flex().flex_shrink_0().h(self.px(32.)).pl(px(40.)).pr(px(17.)).gap(px(10.)).border_b_1().border_color(l.divider).text_color(l.ink2).whitespace_nowrap()
            .child(head(say("Name")).flex_1().min_w_0()).when(bar, |d| d.child(head(say("Used space")).w(self.px(BAR)).flex_shrink_0()))
            .child(head(say("Free space")).w(self.px(free)).flex_shrink_0().text_right()).when(shields, |d| d.child(div().w(last).flex_shrink_0()));
        let line = |id: &'static str, of: String, high: f32| h_flex().id(format!("{id} {of}")).w_full().flex_shrink_0().h(self.px(high)).pl(px(9.)).pr(px(12.)).gap(px(10.)).rounded(px(5.)).border_1().whitespace_nowrap();
        let rows = self.drives.iter().map(|d| {
            let s = Stop::Drive(d.root.clone());
            let row = line("first-row", letter(&d.root), 38.).border_color(self.ring(&s, clear)).when(self.is_lit(d), |x| x.bg(l.hover))
                .tooltip(Self::tip(Self::drive_words(d)))
                .child(Icon::new(if d.network { I::Network } else { I::HardDrive }).size(self.px(16.)).text_color(l.ink2))
                .child(h_flex().flex_1().min_w_0().gap(px(8.)).child(self.drive_name(d)).when(is_nearly_full(d), |x| x.child(self.full_sign())))
                .when(bar, |x| x.child(h_flex().w(self.px(BAR)).flex_shrink_0().gap(px(8.)).child(self.bar(part(d), self.fill(d))).child(div().w(self.px(46.)).text_right().text_color(l.ink2).child(text::percent(used(d), d.all)))))
                .child(div().w(self.px(free)).flex_shrink_0().text_right().child(text::size(d.free)))
                .when(shields, |x| x.child(h_flex().w(last).flex_shrink_0().justify_end().when(self.is_fast(d), |x| x.child(self.fast_button("list-fast", d, words, cx)))));
            self.stops_at(row, s, cx)
        });
        let late = self.late().map(|(root, network, _)| line("first-late", letter(root), 38.).border_color(clear).text_color(l.ink3)
            .child(Icon::new(if *network { I::Network } else { I::HardDrive }).size(self.px(16.)).text_color(l.ink3)).child(letter(root)).child(say("Connecting…")));
        let recent: Vec<_> = self.recent().map(|r| {
            let words = |s: std::borrow::Cow<str>| s.replace(char::is_control, " ");
            let (name, around) = (words(r.file_name().unwrap_or(r.as_os_str()).to_string_lossy()), words(r.parent().unwrap_or(Path::new("")).to_string_lossy()));
            let s = Stop::Recent(r.clone());
            let row = line("first-recent", r.to_string_lossy().into_owned(), 30.).border_color(self.ring(&s, clear)).when(self.first.at.as_ref() == Some(&s), |x| x.bg(l.hover))
                .child(Icon::new(I::Folder).size(self.px(16.)).text_color(folder_ink(l))).child(div().min_w_0().overflow_hidden().text_ellipsis().child(name))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_color(l.ink3).child(around));
            self.stops_at(row, s, cx)
        }).collect();
        let rows = v_flex().id("first-rows").size_full().overflow_y_scroll().track_scroll(&self.first.list).p(px(4.)).children(rows).children(late)
            .when(!recent.is_empty(), |d| d.child(div().flex_shrink_0().px(px(10.)).pt(px(14.)).pb(px(6.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Recent"))).children(recent));
        v_flex().size_full().child(heads).child(div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical("first-bar", &self.first.list, ScrollbarMode::Scrolling)))
    }

    /// Each drive as large as it is beside the others, and in it what is used and what is free. In a place about so wide and high.
    fn first_map(&self, wide: f32, high: f32, cx: &Context<Self>) -> Div {
        let l = &self.look;
        // (for the shapes only: a tile's place is a part of the room there really is)
        let area = map::Rect::new(0., 0., (wide - 16.).max(1.), (high - 8. - 42. * l.text).max(1.));
        let signs = wide / l.text >= 24. + [say("Drives by size"), say("Used space"), say("Free space")].map(about_wide).iter().sum::<f32>() + 66.;
        let sign = |on: bool, s: &'static str| h_flex().flex_shrink_0().gap(px(6.)).child(div().size(px(11.)).rounded(px(2.)).border_1().border_color(l.ink3).when(on, |d| d.bg(l.accent.opacity(0.3)).border_color(l.accent.opacity(0.5)))).child(s);
        let head = h_flex().flex_shrink_0().h(self.px(42.)).px(px(12.)).gap(px(16.)).overflow_hidden().text_color(l.ink2).whitespace_nowrap()
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(say("Drives by size"))).when(signs, |d| d.child(sign(true, say("Used space"))).child(sign(false, say("Free space"))));
        let sizes: Vec<u64> = self.drives.iter().map(|d| d.all).collect();
        let tiles = places_of(&sizes, area, LEAST * l.text).into_iter().map(|(i, r)| {
            div().absolute().left(relative(r.x / area.w)).top(relative(r.y / area.h)).w(relative(r.w / area.w)).h(relative(r.h / area.h)).p(px(1.5)).child(self.drive_tile(&self.drives[i], r.w - 3., r.h - 3., cx))
        });
        v_flex().size_full().bg(l.content).child(head).child(div().flex_1().min_h_0().px(px(8.)).pb(px(8.)).child(div().relative().size_full().children(tiles)))
    }

    fn drive_tile(&self, d: &Drive, wide: f32, high: f32, cx: &Context<Self>) -> Stateful<Div> {
        let l = &self.look;
        let (w, h) = (wide / l.text, high / l.text);
        let (lit, full, ink) = (self.is_lit(d), is_nearly_full(d), self.fill(d));
        // (a line over what is in it, with its name or only its letter; where that has no room either, the letter lies in it)
        let headed = h >= 58.;
        let named = headed && w >= 84.;
        let large = w >= 210. && h >= 150.;
        let across = w >= h;
        let words = |s: u64, name: &'static str, part: f32| {
            let (w, h) = if across { (w * part, h - 34.) } else { (w, (h - 34.) * part) };
            let both = w >= about_wide(name) + 22. && h >= if large { 62. } else { 50. };
            (named && w >= 74. && h >= 26.).then(|| v_flex().px(px(10.)).py(px(if both { 8. } else { 3. })).whitespace_nowrap()
                .child(div().text_size(self.px(if large && both { 20. } else { 13. })).child(text::size(s))).when(both, |x| x.child(div().text_color(l.ink2).child(name))))
        };
        let taken = part(d);
        // (a nearly full one is all fill: a light one, with its edge drawn, and the sign and the words beside the name)
        let shade = ink.opacity(match (full, lit) { (true, false) => 0.12, (true, true) => 0.19, (false, false) => 0.3, (false, true) => 0.42 });
        let fill = div().flex_shrink_0().overflow_hidden().bg(shade).when(full, |x| x.border_color(ink.opacity(0.7)))
            .when(across, |x| x.h_full().w(relative(taken)).when(full, |x| x.border_r_2())).when(!across, |x| x.w_full().h(relative(taken)).when(full, |x| x.border_b_2()))
            .children(words(used(d), say("Used space"), taken));
        let free = div().flex_1().min_w_0().min_h_0().overflow_hidden().children(words(d.free, say("Free space"), 1. - taken));
        let at = letter(&d.root);
        // (in the narrowest only the letter itself)
        let short = if w >= 30. { at.clone() } else { at.trim_end_matches(':').to_string() };
        // (what the line has room for, beside a name that is not cut: the sign, the shield, the size, and their words last)
        let name = if d.label.is_empty() { 20. } else { about_wide(&d.label) + 33. };
        let mut left = w - 20. - name - if full { 22. } else { 0. };
        let cut = left < 0. && left + name < 90.;
        let mut has_room = |wide: f32| {
            let fits = left >= wide;
            left -= if fits { wide } else { 0. };
            fits
        };
        let shield = self.is_fast(d) && has_room(40.);
        let (sized, warned) = (has_room(62.), full && has_room(about_wide(say("Almost full"))));
        let shield_words = shield && has_room(about_wide(say("Fast scan")) + 16.);
        let head = h_flex().flex_shrink_0().h(self.px(34.)).whitespace_nowrap().overflow_hidden();
        let head = if named {
            head.pl(px(10.)).pr(px(2.)).gap(px(8.)).child(if cut { div().child(at.clone()) } else { self.drive_name(d) }.font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_color(l.ink3).when(sized, |x| x.child(text::size(d.all))))
                .when(full, |x| x.child(h_flex().flex_shrink_0().gap(px(5.)).pr(px(8.)).text_color(l.caution()).child(self.full_sign()).when(warned, |x| x.child(say("Almost full")))))
                .when(shield, |x| x.child(self.fast_button("map-fast", d, shield_words, cx)))
        } else {
            head.justify_center().gap(px(4.)).font_weight(FontWeight::SEMIBOLD).child(short.clone()).when(full && w >= 50., |x| x.child(self.full_sign()))
        };
        let s = Stop::Drive(d.root.clone());
        let ring = self.ring(&s, if lit { l.ink2 } else { l.border });
        let tile = div().id(format!("first-tile {at}")).relative().size_full().flex().flex_col().overflow_hidden().rounded(px(3.)).border_1().border_color(ring).bg(l.hover).tooltip(Self::tip(Self::drive_words(d)))
            .when(headed, |x| x.child(head)).child(div().flex_1().min_h_0().flex().when(!across, |x| x.flex_col()).child(fill).child(free))
            .when(!headed, |x| x.child(div().absolute().inset_0().flex().items_center().justify_center().gap(px(4.)).text_size(self.px(12.)).font_weight(FontWeight::SEMIBOLD).child(short).when(full && w >= 50., |x| x.child(self.full_sign()))));
        self.stops_at(tile, s, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{Stop, To, columns, is_nearly_full, places_of, pointed, step, stops};
    use crate::win::Drive;
    use rustytree_scan::map::Rect;
    use std::path::PathBuf;

    #[test]
    fn the_keys_reach_everything_on_the_first_screen() {
        let p = PathBuf::from;
        let all = stops(false, [(p("C:\\"), true), (p("N:\\"), false), (p("X:\\"), true)].into_iter(), [p("C:\\a")].into_iter(), false);
        let (c, cf, n, x, xf, a) = (Stop::Drive(p("C:\\")), Stop::Fast(p("C:\\")), Stop::Drive(p("N:\\")), Stop::Drive(p("X:\\")), Stop::Fast(p("X:\\")), Stop::Recent(p("C:\\a")));
        assert_eq!(all, [c.clone(), cf.clone(), n.clone(), x.clone(), xf.clone(), a.clone(), Stop::Folder, Stop::Settings, Stop::Bin]);
        // Tab goes through all of them and around, and back again
        let (mut now, mut seen) = (None, Vec::new());
        for _ in 0..all.len() {
            now = step(&all, now.as_ref(), To::Next);
            seen.extend(now.clone());
        }
        assert_eq!(seen, all);
        assert_eq!((step(&all, now.as_ref(), To::Next), step(&all, Some(&c), To::Before), step(&all, None, To::Before)), (Some(c.clone()), Some(Stop::Bin), Some(Stop::Bin)));
        // the arrows go from line to line, and stay at the ends
        let go = |from: &Stop, to| step(&all, Some(from), to).unwrap();
        assert_eq!([go(&c, To::Down), go(&cf, To::Down), go(&n, To::Down), go(&x, To::Down), go(&a, To::Down)], [n.clone(), n.clone(), x.clone(), a.clone(), a.clone()]);
        assert_eq!([go(&a, To::Up), go(&xf, To::Up), go(&n, To::Up), go(&cf, To::Up), go(&c, To::Up)], [x.clone(), n.clone(), c.clone(), cf.clone(), c.clone()]);
        assert_eq!([go(&c, To::Beside), go(&n, To::Beside), go(&cf, To::Beside), go(&cf, To::Back), go(&x, To::Back), go(&a, To::Beside)], [cf.clone(), n.clone(), cf.clone(), c.clone(), x.clone(), a.clone()]);
        assert_eq!([go(&Stop::Folder, To::Down), go(&Stop::Folder, To::Beside), go(&Stop::Settings, To::Back), go(&Stop::Folder, To::Back), go(&Stop::Settings, To::Up), go(&Stop::Settings, To::Beside), go(&Stop::Bin, To::Beside)],
            [c.clone(), Stop::Settings, Stop::Folder, Stop::Folder, Stop::Settings, Stop::Bin, Stop::Bin]);
        // the question over the list comes first, and its buttons lie side by side
        let asked = stops(true, [(p("C:\\"), true)].into_iter(), [].into_iter(), false);
        let [yes, no, later] = [Some(true), Some(false), None].map(Stop::Newer);
        let go = |from: Option<&Stop>, to| step(&asked, from, to).unwrap();
        assert_eq!([go(None, To::Next), go(Some(&yes), To::Beside), go(Some(&later), To::Beside), go(Some(&no), To::Back), go(Some(&yes), To::Down), go(Some(&later), To::Next)], [yes.clone(), no.clone(), later.clone(), yes.clone(), c.clone(), c.clone()]);
        // a drive that went away while it was chosen
        assert_eq!(step(&all, Some(&Stop::Drive(p("Z:\\"))), To::Down), Some(c.clone()));
        // with administrator rights no folder is chosen, and without any drive there are still the settings
        assert_eq!(stops(false, [].into_iter(), [].into_iter(), true), [Stop::Settings, Stop::Bin]);
    }

    #[test]
    fn the_button_in_a_line_and_the_line_agree_where_the_pointer_is() {
        let (d, f, other) = (Stop::Drive("C:\\".into()), Stop::Fast("C:\\".into()), Stop::Drive("D:\\".into()));
        let go = |from: Option<&Stop>, told: &[(&Stop, bool)]| told.iter().fold(from.cloned(), |now, (s, on)| pointed(now, s, *on));
        // onto the button from outside, whichever of the two says so first; off it into the line; and away from both
        assert_eq!((go(None, &[(&d, true), (&f, true)]), go(None, &[(&f, true), (&d, true)])), (Some(f.clone()), Some(f.clone())));
        assert_eq!(go(Some(&f), &[(&f, false)]), Some(d.clone()));
        assert_eq!((go(Some(&f), &[(&f, false), (&d, false)]), go(Some(&f), &[(&d, false), (&f, false)])), (None, None));
        // from line to line
        assert_eq!((go(Some(&d), &[(&other, true), (&d, false)]), go(Some(&d), &[(&d, false), (&other, true)])), (Some(other.clone()), Some(other)));
    }

    #[test]
    fn a_drive_is_nearly_full_below_a_tenth() {
        let d = |all, free| Drive { root: "C:\\".into(), label: String::new(), fs: String::new(), fixed: true, network: false, all, free };
        assert_eq!([d(1000, 100), d(1000, 99), d(1000, 0), d(1000, 1000)].map(|d| is_nearly_full(&d)), [false, true, true, false]);
    }

    #[test]
    fn every_drive_has_a_tile_that_can_be_hit_and_they_fill_the_map() {
        let tb = 1u64 << 40;
        let area = Rect::new(0., 0., 700., 590.);
        assert!(places_of(&[], area, 30.).is_empty());
        for sizes in [vec![tb], vec![tb, 4 * tb, 7 * tb, 14 * tb], vec![20 * tb, 14 * tb, 7 * tb, 4 * tb, 4 * tb, 2 * tb, tb, tb, tb / 2, tb / 8, tb / 64, tb / 128]] {
            let tiles = places_of(&sizes, area, 30.);
            let mut seen: Vec<_> = tiles.iter().map(|t| t.0).collect();
            seen.sort();
            assert_eq!(seen, (0..sizes.len()).collect::<Vec<_>>());
            assert!((tiles.iter().map(|t| t.1.area()).sum::<f32>() - area.area()).abs() < 1.);
            assert!(tiles.iter().all(|t| t.1.w >= 18. && t.1.h >= 18.), "{sizes:?}");
            // the largest is still the largest
            let largest = tiles.iter().max_by(|a, b| a.1.area().total_cmp(&b.1.area())).unwrap().0;
            assert_eq!(sizes[largest], *sizes.iter().max().unwrap());
        }
    }

    #[test]
    fn a_narrow_list_drops_the_words_first_and_then_the_bar() {
        assert_eq!([columns(575., 74., 115.), columns(480., 74., 115.), columns(317., 74., 115.)], [(78., true, true), (78., true, false), (78., false, false)]);
        // (a language with long words)
        assert_eq!([columns(575., 111., 200.), columns(317., 150., 200.), columns(229., 111., 200.)], [(111., true, false), (109., false, false), (78., false, false)]);
    }
}
